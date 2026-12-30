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
	DeviceError, HTTP_URL_BYTES, HttpRequest, ImageId, JsEngine, LogLevel, Platform, ServiceReply,
	ServiceRequest, TextSystem,
};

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

/// 取得中の URL と、取得済みの中身。
#[derive(Default)]
pub(crate) struct RemoteImages {
	pending: BTreeMap<Rc<str>, Download>,
	/// 通信を止められないホストでは、完了まで枠だけを残す。
	loading: BTreeMap<u64, Option<Rc<str>>>,
	/// 番号順に取り出す。途中の一件を取り消しても、ほかの順序は変えない。
	waiting: BTreeMap<u64, Rc<str>>,
	/// 後ろほど最近使った中身。
	cache: VecDeque<(Rc<str>, Vec<u8>)>,
	size: usize,
}

impl RemoteImages {
	/// 画像の取得に使った番号かを返す。
	pub(crate) fn owns(&self, token: u64) -> bool {
		token > FIRST_TOKEN
	}

	/// 残した中身を最後に移し、コピーせずに貸し出す。
	fn cached(&mut self, url: &str) -> Option<&[u8]> {
		let index = self.cache.iter().rposition(|(other, _)| &**other == url)?;
		let entry = self.cache.remove(index)?;

		self.cache.push_back(entry);
		Some(&self.cache.back()?.1)
	}

	/// 未取得だった中身を残し、上限を超えた分は古い順に捨てる。
	fn keep(&mut self, url: Rc<str>, data: Vec<u8>) {
		self.size += data.len();
		self.cache.push_back((url, data));

		while self.size > CACHE_BYTES || self.cache.len() > CACHE_ENTRIES {
			let Some((_, old)) = self.cache.pop_front() else {
				break;
			};

			self.size -= old.len();
		}
	}

	/// 残した中身をすべて捨てる。表示中の画像の画素はホストが持つので、画面は変わらない。
	pub(crate) fn forget(&mut self) {
		self.cache = VecDeque::new();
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

		let Some(data) = self.remote_images.cached(url) else {
			if !self.remote_images.want(url, id) {
				self.remote_image_failed(url, "Too many pending downloads");
				return self.image_result(id, None);
			}

			return self.start_remote_images();
		};

		if !self.platform.load_image_data(id, data) {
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
				let users = self.waiting_images(&url);

				if users.is_empty() {
					return;
				}

				let mut failed = false;

				for id in users {
					if !self.platform.load_image_data(id, &data) {
						failed = true;
						self.image_result(id, None);
					}
				}

				if failed {
					self.remote_image_failed(&url, "This format is not supported");
				} else {
					self.remote_images.keep(url, data);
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
		let shown = url.split('?').next().unwrap_or_default();
		let message = format!("Cannot load the image: {shown}: {reason}");

		self.log(LogLevel::Error, &message);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 新規の URL を断る状態でも、待ち行列を増やさず共有できる。
	#[test]
	fn limit_waiting_urls_but_allow_sharing() {
		let mut images = RemoteImages::default();

		for index in 0..WAITING_LIMIT {
			assert!(images.want(&index.to_string(), index as u64));
		}

		assert!(!images.want("extra", u64::MAX));
		assert!(images.want("0", u64::MAX));
		assert_eq!(images.pending["0"].users.len(), 2);
		assert_eq!(images.waiting.len(), WAITING_LIMIT);
		assert_eq!(images.pending.len(), WAITING_LIMIT);
	}

	/// 小さな画像にも件数の上限があり、最近使ったものが優先して残る。
	#[test]
	fn limit_cached_urls() {
		let mut images = RemoteImages::default();

		for index in 0..CACHE_ENTRIES {
			images.keep(index.to_string().into(), vec![1]);
		}

		assert_eq!(images.cached("0"), Some([1].as_slice()));
		images.keep("extra".into(), vec![2]);
		assert_eq!(images.cache.len(), CACHE_ENTRIES);
		assert_eq!(images.size, CACHE_ENTRIES);
		assert_eq!(images.cached("0"), Some([1].as_slice()));
		assert!(images.cached("1").is_none());
	}

	/// 残した中身は上限まで持ち、捨てると合計の大きさも 0 に戻る。
	#[test]
	fn kept_data_is_bounded_and_can_be_forgotten() {
		let mut images = RemoteImages::default();

		images.keep("a".into(), vec![0; CACHE_BYTES / 2]);
		images.keep("b".into(), vec![0; CACHE_BYTES / 2]);
		images.keep("c".into(), vec![0; CACHE_BYTES / 2]);
		assert_eq!(images.size, CACHE_BYTES);
		assert!(images.cached("a").is_none());

		images.forget();
		assert_eq!(images.size, 0);
		assert!(images.cached("c").is_none());
	}
}
