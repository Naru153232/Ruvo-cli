//! アプリの画像とフォントを受け取り、画像の読み込みをホストに頼む。

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::rc::Rc;

use ruvo_platform::{JsEngine, LogLevel, NodeId, Platform, Size, TextSystem, VectorImage};
use ruvo_protocol::{ASSET_PREFIX, Asset};

use crate::css::font_face::FaceSource;
use crate::engine::Engine;
use crate::fonts::WantedFace;
use crate::svg;
use crate::tree::{ImageOwner, ImageState};

/// 写真選択の上限を含む 4 MiB。展開用の領域を確保する前に符号化後の長さも調べる。
const DATA_BYTES: usize = 4 * 1024 * 1024;

/// 未対応の種類や壊れたデータも含め、画像本体をファイル名やログに渡さない。
fn is_data(source: &str) -> bool {
	source
		.trim_start()
		.get(..5)
		.is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

/// 写真のデータ URL は明示した種類とファイルの先頭が一致するときだけホストに渡す。
fn data_image(source: &str) -> Option<Vec<u8>> {
	if source.len() > DATA_BYTES.div_ceil(3) * 4 + 32 {
		return None;
	}

	let (header, body) = source.split_once(',')?;
	let signature: &[u8] = if header.eq_ignore_ascii_case("data:image/png;base64") {
		b"\x89PNG\r\n\x1a\n"
	} else if header.eq_ignore_ascii_case("data:image/jpeg;base64") {
		b"\xff\xd8\xff"
	} else {
		return None;
	};

	if body.len() > DATA_BYTES.div_ceil(3) * 4 {
		return None;
	}

	let bytes = STANDARD.decode(body).ok()?;

	(bytes.len() <= DATA_BYTES && bytes.starts_with(signature)).then_some(bytes)
}

/// 取得時と展開時で同じ表示名を使う。問い合わせ、フラグメント、一時画像の名前は出さない。
pub(crate) fn image_error(source: &str, reason: &str) -> String {
	if is_data(source) || source.starts_with("blob:") || source.starts_with("ruvo-photo:") {
		return "Cannot load the temporary image".to_owned();
	}

	let source = source.strip_prefix(ASSET_PREFIX).unwrap_or(source);
	let shown = source.split(['?', '#']).next().unwrap_or_default();

	format!("Cannot load the image: {shown}: {reason}")
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 届いたファイルを反映する。中身が変わった画像は読み直す。
	pub(crate) fn apply_assets(&mut self, assets: Vec<Asset>, removed: &[String], full: bool) {
		if full || !removed.is_empty() {
			let active: HashSet<_> = assets.iter().map(|asset| asset.id.as_str()).collect();

			if full {
				// 切断中の削除は差分に出てこないので、再接続時に現行の一覧と照合する。
				self.assets.retain(|id, _| active.contains(id.as_str()));
				self.file_vectors
					.retain(|id, _| active.contains(id.as_str()));
				self.font_assets.retain(&active);
			} else {
				for id in removed {
					// 差し替えも含むときは、登録に成功するまで旧版を残す。
					if !active.contains(id.as_str()) {
						self.assets.remove(id);
						self.file_vectors.remove(id);
						self.font_assets.remove(id);
					}
				}
			}
		}

		let mut added = false;

		for Asset { id, data } in assets {
			if is_font(&id) {
				match self.font_assets.register(&mut self.text, &id, data) {
					Ok(None) => continue,
					Ok(Some(names)) => {
						added = true;
						let message = format!("Loaded the font: {id}: {}", names.join(", "));

						self.log(LogLevel::Info, &message);
					}
					Err(error) => {
						let message = format!("Cannot load the font: {id}: {error}");

						self.log(LogLevel::Error, &message);
					}
				}
			} else if self.assets.get(&id).is_none_or(|file| **file != data) {
				let source = format!("{ASSET_PREFIX}{id}");

				self.file_vectors.remove(&id);
				self.assets.insert(id, data.into());
				self.reload_images(&source);
			}
		}

		// 改名や複数の差し替えもあるので、全件を処理してから一度だけ配置し直す。
		if self.font_assets.release_unused(&mut self.text) || added {
			self.invalidate_fonts();
		}

		self.sync_font_faces();
	}

	/// 登録する `@font-face` を、今のスタイルと届いた素材に合わせる。
	pub(crate) fn sync_font_faces(&mut self) {
		let wanted = (self.styles.font_faces(&self.viewport))
			.map(|rule| {
				let mut files = Vec::new();
				let mut locals = Vec::new();

				for source in &rule.sources {
					match source {
						FaceSource::Asset(id) => files.extend(self.font_assets.key(id)),
						FaceSource::Local(name) => locals.push(name.clone()),
					}
				}

				WantedFace {
					face: rule.face.clone(),
					files,
					locals,
				}
			})
			.collect();

		if let Some(errors) = self.font_assets.set_faces(&mut self.text, wanted) {
			for message in errors {
				self.log(LogLevel::Error, &message);
			}

			self.invalidate_fonts();
			self.dirty = true;
		}
	}

	/// 書体の変更後は、非表示の要素も古い字形や計測結果を持ち続けない。
	pub(crate) fn invalidate_fonts(&mut self) {
		// 名前で書体を引くホストでは、命令が同じでも字形が変わる。
		self.repaint = true;

		for node in self.tree.nodes.values_mut() {
			node.layout.runs.clear();
			node.layout.cache = Default::default();
		}

		self.tree.needs_layout = true;
	}

	/// 同じ画像を使うすべての要素で、読み込みをやり直す。
	fn reload_images(&mut self, source: &str) {
		let users = self.tree.nodes.iter_mut().filter_map(|(id, node)| {
			let image = node.element_mut()?.image.as_ref()?;

			(image.source == source).then_some(*id)
		});

		for node in users.collect::<Vec<_>>() {
			self.start_image(node, Some(source));
		}

		if let Some(old) = self.tree.pictures.remove(source) {
			self.tree.release_image(old);
			self.start_picture(source.into());
		}
	}

	/// 背景で使う画像を、いま使う指定先に合わせる。使わなくなった画像は手放す。
	pub(crate) fn sync_pictures(&mut self) {
		if !std::mem::take(&mut self.tree.stale_pictures) {
			return;
		}

		let used: BTreeSet<Rc<str>> = (self.tree.nodes.values())
			.flat_map(|node| node.style.paint.background_urls().cloned())
			.collect();
		let unused: Vec<_> = self
			.tree
			.pictures
			.keys()
			.filter(|url| !used.contains(*url))
			.cloned()
			.collect();

		for url in unused {
			if let Some(image) = self.tree.pictures.remove(&url) {
				self.tree.release_image(image);
			}
		}

		for url in used {
			if !self.tree.pictures.contains_key(&url) {
				self.start_picture(url);
			}
		}
	}

	/// 背景で使う画像の読み込みをホストに頼む。
	fn start_picture(&mut self, url: Rc<str>) {
		let image = ImageState::new(self.next_image, &url);
		let id = image.id;

		self.next_image += 1;
		self.tree.pictures.insert(url.clone(), image);
		self.tree
			.image_owners
			.insert(id, ImageOwner::Background(url.clone()));
		self.fetch_image(id, &url);
		self.dirty = true;
	}

	/// 読み込みの番号から、画像と、それを持つ要素を返す。背景の画像は、要素を持たない。
	fn image_mut(&mut self, id: u64) -> Option<(Option<NodeId>, &mut ImageState)> {
		match self.tree.image_owners.get(&id)? {
			ImageOwner::Background(url) => Some((None, self.tree.pictures.get_mut(url)?)),
			ImageOwner::Node(node) => {
				let image = self
					.tree
					.nodes
					.get_mut(node)?
					.element_mut()?
					.image
					.as_mut()?;

				Some((Some(*node), image))
			}
		}
	}

	/// `src` が変わったときに読み込む。同じ値なら何もしない。
	pub(crate) fn load_image(&mut self, node: NodeId, source: Option<&str>) {
		let element = self.tree.get_mut(node).and_then(|node| node.element_mut());
		let current = element.and_then(|element| element.image.as_ref());

		if current.map(|image| &*image.source) != source {
			self.start_image(node, source);
		}
	}

	/// 前の画像を解放し、新しい画像の読み込みをホストに頼む。
	fn start_image(&mut self, node: NodeId, source: Option<&str>) {
		let Some(element) = self.tree.get_mut(node).and_then(|node| node.element_mut()) else {
			return;
		};

		let old = element.image.take();
		let id = self.next_image;

		element.image = source.map(|source| Box::new(ImageState::new(id, source)));

		if let Some(old) = old {
			self.tree.release_image(*old);
		}

		let Some(source) = source else {
			return;
		};

		self.next_image += 1;
		self.tree.image_owners.insert(id, ImageOwner::Node(node));
		self.fetch_image(id, source);
		self.tree.mark_layout(node);
	}

	/// 通信やファイル読み込みを行わず、メニュー用の SVG だけを解決する。
	pub(crate) fn resolve_menu_icons(&self, items: &mut [ruvo_platform::DialogButton]) {
		let mut left = 256 * 1024;

		for item in items {
			let source = std::mem::take(&mut item.icon);
			let svg = match source.strip_prefix(ASSET_PREFIX) {
				Some(id) if is_svg(id) => self.assets.get(id).map(|data| &data[..]),
				Some(_) => None,
				None => Some(source.as_bytes()),
			};

			if let Some(data) = svg
				&& data.len() <= left.min(crate::dialog::MAX_TEXT)
				&& let Ok(text) = std::str::from_utf8(data)
				&& text.trim_start().starts_with('<')
			{
				left -= data.len();
				item.icon = text.to_owned();
			}
		}
	}

	/// 画像の中身を探し、展開をホストに頼む。
	fn fetch_image(&mut self, id: u64, source: &str) {
		if is_data(source) {
			if let Some(bytes) = data_image(source)
				&& self.platform.load_image_asset(id, &bytes.into())
			{
				return;
			}

			self.image_result(id, None);
			self.log(LogLevel::Error, &image_error(source, ""));
			return;
		}

		// 期限切れや別の撮影の名前は外部の URL として読み込まない。
		if source.starts_with("ruvo-photo:") {
			if let Some(frame) = self.camera.frame(source) {
				self.platform.load_camera_image(id, frame);
			} else {
				self.image_result(id, None);
			}

			return;
		}

		let Some(asset) = source.strip_prefix(ASSET_PREFIX) else {
			// 自分で画像を取得できないホストは、通信の窓口で取得してから展開する。
			if (source.starts_with("https://") || source.starts_with("http://"))
				&& self.platform.service_support().network
			{
				return self.load_remote_image(id, source);
			}

			return self.platform.load_image(id, source);
		};

		if is_svg(asset) && self.load_svg_file(id, asset) {
			return;
		}

		let problem = match self.assets.get(asset) {
			Some(data) if self.platform.load_image_asset(id, data) => return,
			Some(_) => "This format is not supported",
			None => "The file has not arrived",
		};
		let message = image_error(asset, problem);

		self.image_result(id, None);

		self.log(LogLevel::Error, &message);
	}

	/// 同一世代の素材を一度だけ展開する。ブラウザなどが非同期で読む場合は通常の依頼を続ける。
	fn load_svg_file(&mut self, id: u64, asset: &str) -> bool {
		if let Some((ratio, image)) = self.file_vectors.get(asset)
			&& let Some(image) = image.upgrade()
		{
			self.show_vector(id, *ratio, image);
			return true;
		}

		let Some(data) = self.assets.get(asset) else {
			return false;
		};
		let ratio = svg::file_keeps_ratio(data);
		let Some(result) = self.platform.read_svg(data) else {
			if let Some((_, state)) = self.image_mut(id) {
				state.keeps_ratio = ratio;
			}
			return false;
		};
		let image = match result {
			Ok(image) => Rc::new(image),
			Err(error) => {
				let message = image_error(asset, &error);

				self.image_result(id, None);
				self.log(LogLevel::Error, &message);
				return true;
			}
		};

		if !image.unsupported.is_empty() {
			let names = image.unsupported.join("、");
			let message = format!("Showing without unsupported SVG features: {asset}: {names}");

			self.log(LogLevel::Warn, &message);
		}

		self.file_vectors
			.insert(asset.to_owned(), (ratio, Rc::downgrade(&image)));
		self.show_vector(id, ratio, image);
		true
	}

	/// 命令だけを共有し、大きさと読み込みの通知は画像ごとに反映する。
	fn show_vector(&mut self, id: u64, ratio: bool, image: Rc<VectorImage>) {
		if let Some((node, state)) = self.image_mut(id) {
			let size = image.size;

			state.keeps_ratio = ratio;
			state.size = Some(size);
			state.vector = Some(image);
			self.mark_image(node);
			self.image_result(id, Some(size));
		}
	}

	/// 読み込んだ画像の大きさを記録する。
	pub(crate) fn image_loaded(
		&mut self,
		id: u64,
		result: Result<ruvo_platform::Size, String>,
	) -> bool {
		self.remote_images.decoded(id, result.is_ok());
		// 読み直した画像は、番号も命令も同じまま画素だけが変わることがある。
		self.repaint = true;

		let Some((node, image)) = self.image_mut(id) else {
			self.platform.release_image(id);
			return true;
		};

		// 次の SVG を待つ間は表示中の古い画像を解放せず、重複した結果だけを捨てる。
		if image.id != id {
			return true;
		}

		match result {
			Ok(size) => {
				let first = image.shown != Some(id);
				let previous = image.shown.replace(id).filter(|shown| *shown != id);

				// `svg` 要素の大きさは属性から決めてあり、ブラウザが丸めた値で変えない。
				if !image.source.is_empty() {
					image.size = Some(size);
				}

				self.mark_image(node);

				if let Some(previous) = previous {
					self.tree.image_owners.remove(&previous);
					self.platform.release_image(previous);
				}

				if first {
					self.image_result(id, Some(size));
				}
			}
			Err(error) => {
				// ホストの失敗理由に取得時の URL が含まれることがある。
				let reason = if image.source.contains(['?', '#'])
					|| image.source.starts_with("https://")
					|| image.source.starts_with("http://")
				{
					"Cannot decode"
				} else {
					&error
				};
				let message = image_error(&image.source, reason);

				self.log(LogLevel::Error, &message);
				self.image_result(id, None);
			}
		}

		true
	}

	/// 画像が変わったので、要素を配置し直すか、背景を描き直す。
	fn mark_image(&mut self, node: Option<NodeId>) {
		match node {
			Some(node) => self.tree.mark_layout(node),
			None => self.dirty = true,
		}
	}

	/// 読み込みの結果を、次のフレームでアプリに知らせる。コミットの途中で JS を呼ばない。
	pub(crate) fn image_result(&mut self, id: u64, size: Option<Size>) {
		// CSS の背景には load と error の通知先がない。
		if matches!(self.tree.image_owners.get(&id), Some(ImageOwner::Node(_))) {
			self.image_results.push((id, size));
		}

		self.dirty = true;
	}

	/// ためた結果を、画像を持つ要素に知らせる。差し替えや削除の済んだ画像は捨てる。
	pub(crate) fn emit_image_results(&mut self) {
		for (id, size) in std::mem::take(&mut self.image_results) {
			// 一つ前の通知を受けた JS が、要素を消したり画像を変えたりすることがある。
			let Some(&ImageOwner::Node(node)) = self.tree.image_owners.get(&id) else {
				continue;
			};
			let current = self
				.tree
				.get(node)
				.and_then(|value| value.element())
				.and_then(|element| element.image.as_ref());

			if current.is_none_or(|image| image.id != id) {
				continue;
			}

			match size {
				Some(size) => {
					let payload = json!({ "width": size.width, "height": size.height });

					self.emit(node, "load", payload)
				}
				None => self.emit(node, "error", json!({})),
			};
		}
	}
}

/// ファイル名が SVG のものかを返す。
fn is_svg(id: &str) -> bool {
	let extension = Path::new(id).extension().unwrap_or_default();

	extension.eq_ignore_ascii_case("svg")
}

/// ファイル名がフォントのものかを返す。
fn is_font(id: &str) -> bool {
	let extension = Path::new(id).extension().unwrap_or_default();

	["ttf", "otf", "ttc"]
		.iter()
		.any(|font| extension.eq_ignore_ascii_case(font))
}

#[cfg(test)]
mod data_tests {
	use super::*;

	/// base64 の文字数が同じでも、復元後に 1 バイト超える画像は渡さない。
	#[test]
	fn checks_the_decoded_size() {
		let mut bytes = vec![0xff; DATA_BYTES];

		bytes[1] = 0xd8;

		for fits in [true, false] {
			let url = format!("data:image/jpeg;base64,{}", STANDARD.encode(&bytes));

			assert_eq!(data_image(&url).is_some(), fits);
			bytes.push(0);
		}
	}
}
