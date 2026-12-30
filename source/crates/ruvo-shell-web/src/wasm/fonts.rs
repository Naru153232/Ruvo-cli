//! 計測と描画で共有する CSS フォントの番号をブラウザと同期する。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ruvo_platform::{FontFace, msg};

use super::ffi;
use crate::text::{FontFile, FontKey, FontMetrics, Measure, css_string};

/// ブラウザ側に登録したフォントの番号。計測と描画で共有する。
#[derive(Clone, Default)]
pub struct FontTable(Rc<RefCell<Fonts>>);

#[derive(Default)]
struct Fonts {
	ids: HashMap<FontKey, u32>,
	/// 登録番号とその書体名。
	families: Vec<(u32, String)>,
	/// アプリが加えた書体の名前。CSS の `font-family` の形で、コンマで始まる。
	fallback: String,
}

impl Fonts {
	/// 番号は計測・描画の呼び出し中だけ使う。書体そのものと代替候補は残す。
	fn reset_ids(&mut self) {
		if !self.ids.is_empty() {
			self.ids.clear();
			ffi::font_reset();
		}
	}

	/// 消した書体を候補からも外し、古い CSS 文字列の番号を両側で手放す。
	fn refresh(&mut self) {
		let mut fallback = String::new();
		let mut seen = HashSet::new();

		for (_, name) in &self.families {
			if seen.insert(name) {
				fallback.push_str(name);
			}
		}

		if self.fallback != fallback {
			self.fallback = fallback;
			self.reset_ids();
		}
	}
}

impl FontTable {
	/// サイズを連続的に変えるアニメーションでも、両側の一覧をこの数までにする。
	pub(super) const MAX_IDS: usize = 2048;

	/// 番号を返す。初めてのフォントは登録する。
	pub(super) fn id(&self, font: &FontKey) -> u32 {
		if let Some(id) = self.0.borrow().ids.get(font) {
			return *id;
		}

		let mut fonts = self.0.borrow_mut();

		if fonts.ids.len() >= Self::MAX_IDS {
			fonts.reset_ids();
		}

		// 指定した書体にない文字は、OS のフォントより先にアプリの書体で探す。
		let id = ffi::font_register(&format!("{}{}", font.to_css(), fonts.fallback));

		fonts.ids.insert(font.clone(), id);
		id
	}
}

impl Measure for FontTable {
	/// 計測結果の整理に合わせてフォントの番号も捨てる。
	fn reset_ids(&self) {
		self.0.borrow_mut().reset_ids();
	}

	/// `measureText` で測る。
	fn width(&self, font: &FontKey, letter_spacing: f32, text: &str) -> f32 {
		ffi::font_width(self.id(font), letter_spacing, text)
	}

	/// フォントが持つ高さを読む。
	fn metrics(&self, font: &FontKey) -> FontMetrics {
		let (ascent, descent) = ffi::font_metrics(self.id(font));

		FontMetrics { ascent, descent }
	}

	/// すべての別名で登録する。
	fn add_font(&self, file: &FontFile, bytes: &[u8]) -> Result<(), String> {
		self.add_font_for(0, file, bytes)
	}

	/// すべての別名を同じ素材の番号に関連付ける。
	fn add_font_for(&self, key: u32, file: &FontFile, bytes: &[u8]) -> Result<(), String> {
		for family in &file.families {
			if !ffi::font_add(key, family, &file.weight, file.italic, bytes) {
				return Err(msg!("font.browser").to_owned());
			}
		}

		let mut fonts = self.0.borrow_mut();
		// 別名はどれも同じ書体なので、候補には1つだけ加える。
		let entry = (key, format!(", {}", css_string(&file.families[0])));

		if !fonts.families.contains(&entry) {
			fonts.families.push(entry);
			fonts.refresh();
		}

		Ok(())
	}

	/// 代替候補には加えず、別名だけで選べる書体を登録する。
	fn add_face(
		&self,
		key: u32,
		face: &FontFace,
		file: Option<&FontFile>,
		bytes: &[u8],
		local: &str,
	) -> Result<(), String> {
		let weight = match (face.weight, file) {
			(Some((low, high)), _) if low != high => format!("{low} {high}"),
			(Some((low, _)), _) => low.to_string(),
			(None, Some(file)) => file.weight.clone(),
			(None, None) => "normal".to_owned(),
		};
		let italic = face.italic.or(file.map(|file| file.italic));
		let ranges: Vec<_> = (face.unicode_range.iter())
			.map(|(low, high)| format!("U+{low:X}-{high:X}"))
			.collect();

		match ffi::font_face(
			key,
			&face.family,
			&weight,
			italic.unwrap_or(false),
			&ranges.join(", "),
			local,
			bytes,
		) {
			true => Ok(()),
			false => Err(msg!("font.browser").to_owned()),
		}
	}

	/// 削除された素材の書体と、ほかの素材が使っていない代替候補を取り除く。
	fn release_fonts(&self, keys: &[u32]) {
		for key in keys {
			ffi::font_release(*key);
		}

		let mut fonts = self.0.borrow_mut();

		fonts.families.retain(|(key, _)| !keys.contains(key));
		fonts.refresh();
	}
}
