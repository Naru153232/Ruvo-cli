//! 同じ内容のフォントを共有し、最後のパスがなくなった時だけ登録を解く。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ruvo_platform::{FontFace, FontFaceSource, TextSystem};

/// `@font-face` の番号の始まり。素材の番号と重ならないようにする。
const FACE_KEYS: u32 = 1 << 31;

/// 登録したい `@font-face` 一つ。中身は素材の番号で持ち、比較を軽くする。
#[derive(PartialEq)]
pub(crate) struct WantedFace {
	pub face: FontFace,
	/// 届いている `url()` の素材の番号。
	pub files: Vec<u32>,
	/// `local()` の名前。ファイルが使えないときに試す。
	pub locals: Vec<String>,
}

/// フォントのパスと、登録済みの中身。比較に使うバイト列は Parley と共有する。
#[derive(Default)]
pub(crate) struct FontAssets {
	paths: HashMap<String, u32>,
	files: HashMap<u32, Arc<Vec<u8>>>,
	next: u32,
	check_unused: bool,
	/// 登録中の `@font-face` と、その番号。
	faces: Vec<WantedFace>,
	face_keys: Vec<u32>,
	next_face: u32,
}

impl FontAssets {
	/// パスが指す素材の番号を返す。
	pub fn key(&self, id: &str) -> Option<u32> {
		self.paths.get(id).copied()
	}

	/// `@font-face` を `wanted` に合わせる。変わらなければ `None`、変われば失敗の説明を返す。
	///
	/// `url()` を先に試し、どれも使えないときに `local()` を試す。同梱した書体はどの端末にもある。
	pub fn set_faces(
		&mut self,
		text: &mut impl TextSystem,
		wanted: Vec<WantedFace>,
	) -> Option<Vec<String>> {
		if self.faces == wanted {
			return None;
		}

		let mut errors = Vec::new();

		if !self.face_keys.is_empty() {
			text.release_font_assets(&self.face_keys);
			self.face_keys.clear();
		}

		for item in &wanted {
			self.next_face = self.next_face.wrapping_add(1) % FACE_KEYS;

			let key = FACE_KEYS | self.next_face;
			let files = (item.files.iter())
				.filter_map(|file| self.files.get(file))
				.map(FontFaceSource::Data);
			let locals = item.locals.iter().map(|name| FontFaceSource::Local(name));
			let mut failure = "No source is available".to_owned();
			let mut loaded = false;

			for source in files.chain(locals) {
				match text.register_font_face(key, &item.face, source) {
					Ok(()) => {
						loaded = true;
						break;
					}
					Err(error) => failure = error,
				}
			}

			if loaded {
				self.face_keys.push(key);
			} else {
				let family = &item.face.family;

				errors.push(format!(
					"Cannot load the font: @font-face {family}: {failure}"
				));
			}
		}

		self.faces = wanted;
		Some(errors)
	}

	/// 切断中になくなったパスを取り除く。
	pub fn retain(&mut self, active: &HashSet<&str>) {
		let count = self.paths.len();

		self.paths.retain(|id, _| active.contains(id.as_str()));
		self.check_unused |= count != self.paths.len();
	}

	/// 同じ内容がほかのパスから参照されている間は、中身を手放さない。
	pub fn remove(&mut self, id: &str) {
		self.check_unused |= self.paths.remove(id).is_some();
	}

	/// 再送や別名では再登録しない。差し替えに失敗したら以前の対応を残す。
	pub fn register(
		&mut self,
		text: &mut impl TextSystem,
		id: &str,
		data: Vec<u8>,
	) -> Result<Option<Vec<String>>, String> {
		if let Some(&key) = self.paths.get(id)
			&& self.files[&key].as_slice() == data
		{
			return Ok(None);
		}

		if let Some((&key, _)) = self
			.files
			.iter()
			.find(|(_, bytes)| bytes.as_slice() == data)
		{
			self.check_unused |= self.paths.insert(id.to_owned(), key).is_some();
			return Ok(None);
		}

		// 0 はホストの書体に使う。番号が一周しても使用中のものを避ける。
		loop {
			self.next = self.next.wrapping_add(1);

			if self.next != 0 && !self.files.contains_key(&self.next) {
				break;
			}
		}

		let bytes = Arc::new(data);
		let names = text.register_font_asset(self.next, bytes.clone())?;

		self.files.insert(self.next, bytes);
		self.check_unused |= self.paths.insert(id.to_owned(), self.next).is_some();
		Ok(Some(names))
	}

	/// 更新後も利用されるフォントを選び、使わなくなった番号だけをまとめて返す。
	pub fn release_unused(&mut self, text: &mut impl TextSystem) -> bool {
		if !std::mem::take(&mut self.check_unused) {
			return false;
		}

		let active: HashSet<_> = self.paths.values().copied().collect();
		let mut released = Vec::new();

		self.files.retain(|key, _| {
			if active.contains(key) {
				return true;
			}

			released.push(*key);
			false
		});

		if released.is_empty() {
			return false;
		}

		text.release_font_assets(&released);
		true
	}
}
