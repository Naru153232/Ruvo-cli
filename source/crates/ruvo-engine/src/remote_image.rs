//! `Image` の https と http の画像を取得し、取得した中身をメモリに残す。
//!
//! 主な機能
//! - 通信の窓口 ([`ServiceRequest::Http`]) での取得と、同じ URL の依頼のまとめ
//! - 同時に取得する数の制限
//! - 最近使った画像の中身の保持（合計の大きさに上限を置く）

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use ruvo_platform::{
	AssetBytes, DeviceError, HTTP_URL_BYTES, HttpRequest, ImageId, JsEngine, LogLevel, Platform,
	ServiceReply, ServiceRequest, TextSystem,
};

use crate::assets::image_error;
use crate::engine::{Engine, HTTP_REFUSED};

/// SDK の依頼と番号が重ならないように、ここより大きい番号を使う。
const FIRST_TOKEN: u64 = 1 << 62;
/// 作り直した画面に古い通信の結果が届いても、同じ番号は使わない。
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(FIRST_TOKEN + 1);
/// 同時に取得する数。
const IN_FLIGHT: usize = 6;
/// 順番を待つ URL の上限。同じ URL を使う要素は一件と数える。
const WAITING_LIMIT: usize = 1024;
/// 中身が小さくても、URL と管理情報を際限なく残さない。
const CACHE_ENTRIES: usize = 256;
/// 残す中身の合計の上限。
const CACHE_BYTES: usize = 32 * 1024 * 1024;

/// 一つの通信と、それを待つ画像の番号。
struct Download {
	token: u64,
	users: BTreeSet<ImageId>,
}

/// 同じ URL を取り直すことがある。どの取得結果を展開したかは通信番号で区別する。
struct CachedImage {
	token: u64,
	url: Rc<str>,
	/// 表示中の画像を展開し直すために、ホストも同じ領域を参照することがある。
	data: AssetBytes,
}

/// 取得中の URL と、取得済みの中身。
#[derive(Default)]
pub(crate) struct RemoteImages {
	pending: BTreeMap<Rc<str>, Download>,
	/// 通信を止められないホストでは、完了まで枠だけを残す。
	loading: BTreeMap<u64, Option<Rc<str>>>,
	/// 番号順に取り出す。途中の一件を取り消しても、ほかの順序は変えない。
	waiting: BTreeMap<u64, Rc<str>>,
	/// 後ろほど最近使った中身。
	cache: VecDeque<CachedImage>,
	/// 展開の結果が届くまでだけ、画像番号と通信番号を対応させる。
	decoding: BTreeMap<ImageId, u64>,
	size: usize,
}

impl RemoteImages {
	/// 画像の取得に使った番号かを返す。
	pub(crate) fn owns(&self, token: u64) -> bool {
		token > FIRST_TOKEN
	}

	/// 残した中身を最後に移し、コピーせずに共有する。
	fn cached(&mut self, url: &str, id: ImageId) -> Option<AssetBytes> {
		let index = self.cache.iter().rposition(|image| &*image.url == url)?;
		let entry = self.cache.remove(index)?;

		self.decoding.insert(id, entry.token);
		let data = entry.data.clone();

		self.cache.push_back(entry);
		Some(data)
	}

	/// 未取得だった中身を残し、上限を超えた分は古い順に捨てる。
	fn keep(&mut self, token: u64, url: Rc<str>, data: AssetBytes) {
		self.size += data.len();
		self.cache.push_back(CachedImage { token, url, data });

		while self.size > CACHE_BYTES || self.cache.len() > CACHE_ENTRIES {
			let Some(old) = self.cache.pop_front() else {
				break;
			};

			self.size -= old.data.len();
		}
	}

	/// 非同期の展開に失敗したら、そのとき使った世代だけを捨てて再取得できるようにする。
	pub(crate) fn decoded(&mut self, id: ImageId, success: bool) {
		let Some(token) = self.decoding.remove(&id) else {
			return;
		};

		if !success
			&& let Some(index) = self.cache.iter().position(|image| image.token == token)
			&& let Some(old) = self.cache.remove(index)
		{
			self.size -= old.data.len();
		}
	}

	/// 残した中身をすべて捨てる。表示中の画像の画素はホストが持つので、画面は変わらない。
	pub(crate) fn forget(&mut self) {
		self.cache = VecDeque::new();
		self.decoding.clear();
		self.size = 0;
	}

	/// 同じ URL の依頼をまとめ、順番待ちの上限を超える新規の依頼だけを断る。
	fn want(&mut self, url: &str, id: ImageId) -> bool {
		if let Some(download) = self.pending.get_mut(url) {
			download.users.insert(id);
			return true;
		}

		if self.waiting.len() >= WAITING_LIMIT {
			return false;
		}

		let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
		let url = Rc::<str>::from(url);
		let users = BTreeSet::from([id]);

		self.waiting.insert(token, url.clone());
		self.pending.insert(url, Download { token, users });
		true
	}

	/// 最後の利用者が消えたら待機を取り消し、通信中ならホストに中止を頼む。
	pub(crate) fn release(&mut self, platform: &mut impl Platform, url: &str, id: ImageId) {
		self.decoding.remove(&id);

		let Some(download) = self.pending.get_mut(url) else {
			return;
		};

		if !download.users.remove(&id) || !download.users.is_empty() {
			return;
		}

		let token = download.token;

		self.pending.remove(url);

		if self.waiting.remove(&token).is_some() {
			return;
		}

		if platform.cancel_image_download(token) {
			self.loading.remove(&token);
		} else {
			self.loading.insert(token, None);
		}
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 残した中身があればすぐに展開し、なければ取得を頼む。
	pub(crate) fn load_remote_image(&mut self, id: u64, url: &str) {
		if url.starts_with("http://") && !self.allows_http() {
			self.log(LogLevel::Error, HTTP_REFUSED);
			return self.image_result(id, None);
		}

		if url.len() > HTTP_URL_BYTES {
			self.log(LogLevel::Error, "Cannot load the image: URL too long");
			return self.image_result(id, None);
		}

		let Some(data) = self.remote_images.cached(url, id) else {
			if !self.remote_images.want(url, id) {
				self.remote_image_failed(url, "Too many pending downloads");
				return self.image_result(id, None);
			}

			return self.start_remote_images();
		};

		if !self.platform.load_image_asset(id, &data) {
			self.remote_images.decoded(id, false);
			self.remote_image_failed(url, "This format is not supported");
			self.image_result(id, None);
		}
	}

	/// 空きがある間、順番待ちの取得を始める。
	pub(crate) fn start_remote_images(&mut self) {
		while self.remote_images.loading.len() < IN_FLIGHT {
			let Some((token, url)) = self.remote_images.waiting.pop_first() else {
				return;
			};
			let mut image = HttpRequest::image(url.to_string());

			// OpenStreetMap は、通信の部品の既定の User-Agent を拒否する。
			if url.starts_with("https://tile.openstreetmap.org/") {
				image.headers.push((
					"user-agent".to_owned(),
					"Ruvo-MapView (+https://ruvodev.com)".to_owned(),
				));
			}

			let request = ServiceRequest::Http(image);
			let started = request
				.validate()
				.and_then(|()| self.platform.start_service(token, request));

			match started {
				Ok(()) => {
					self.remote_images.loading.insert(token, Some(url));
				}
				Err(_) => self.fail_waiting_images(&url, "Cannot start the download"),
			}
		}
	}

	/// 取得した中身を、同じ URL を待つすべての要素に渡す。
	pub(crate) fn finish_remote_image(
		&mut self,
		token: u64,
		result: Result<ServiceReply, DeviceError>,
	) {
		let Some(Some(url)) = self.remote_images.loading.remove(&token) else {
			return;
		};

		match result {
			Ok(ServiceReply::Image(data)) => {
				let data = AssetBytes::from(data);
				let users = self.waiting_images(&url);

				if users.is_empty() {
					return;
				}

				let mut failed = false;

				for &id in &users {
					if !self.platform.load_image_asset(id, &data) {
						failed = true;
						self.image_result(id, None);
					}
				}

				if failed {
					self.remote_image_failed(&url, "This format is not supported");
				} else {
					self.remote_images
						.decoding
						.extend(users.into_iter().map(|id| (id, token)));
					self.remote_images.keep(token, url, data);
				}
			}
			_ => self.fail_waiting_images(&url, "Cannot download"),
		}
	}

	/// 取得が終わった URL を外し、まだ結果を待っている画像だけを返す。
	fn waiting_images(&mut self, url: &str) -> BTreeSet<ImageId> {
		self.remote_images
			.pending
			.remove(url)
			.map(|download| download.users)
			.unwrap_or_default()
	}

	/// この URL を待つすべての要素に失敗を知らせる。
	fn fail_waiting_images(&mut self, url: &str, reason: &str) {
		self.remote_image_failed(url, reason);

		for id in self.waiting_images(url) {
			self.image_result(id, None);
		}
	}

	/// 失敗を記録する。URL には秘密の値が含まれることがあるので、問い合わせの部分は出さない。
	fn remote_image_failed(&mut self, url: &str, reason: &str) {
		self.log(LogLevel::Error, &image_error(url, reason));
	}
}

#[cfg(test)]
mod tests;
