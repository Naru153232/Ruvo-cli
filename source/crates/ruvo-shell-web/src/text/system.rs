//! ブラウザの計測を使う [`TextSystem`]。

use std::rc::Rc;
use std::sync::Arc;

use ruvo_platform::{Exclusion, FontFace, FontFaceSource, Paragraph, TextLayout, TextSystem};

use super::around::break_lines_around;
use super::font_collection::FontParts;
use super::font_file::FontFile;
use super::lines::{Source, break_lines};
use super::measure::{CachedMeasure, Measure};
use super::query::BrowserLayout;

/// 計測の方法を差し替えられる文字の配置。
pub struct BrowserText<M> {
	measure: Rc<CachedMeasure<M>>,
}

impl<M: Measure> BrowserText<M> {
	/// 計測の方法を決めて作る。
	pub fn new(measure: M) -> Self {
		Self {
			measure: Rc::new(CachedMeasure::new(measure)),
		}
	}

	/// `@font-face` のファイルを、書体ごとに別名で計測側に渡す。
	fn install_face(&self, key: u32, face: &FontFace, bytes: &[u8]) -> Result<(), String> {
		let parts = FontParts::read(bytes)?;

		for index in 0..parts.count() {
			let file = FontFile::parse(bytes, index)?;

			self.measure
				.add_face(key, face, Some(&file), &parts.build(index)?, "")?;
		}

		Ok(())
	}

	/// まとめたファイルでは書体ごとに、同じ登録番号で計測側に渡す。
	fn install(&self, key: u32, bytes: &[u8]) -> Result<Vec<String>, String> {
		let parts = FontParts::read(bytes)?;
		// 一部だけを登録した状態にならないよう、先にすべてを読む。
		let faces = (0..parts.count())
			.map(|index| FontFile::parse(bytes, index))
			.collect::<Result<Vec<_>, _>>()?;
		let mut families = Vec::new();
		let mut failure = None;

		for (index, face) in (0..).zip(faces) {
			let added = parts
				.build(index)
				.and_then(|bytes| self.measure.add_font(key, &face, &bytes));

			// ブラウザが一部の書体だけを断っても、残りは使える。理由はブラウザの記録に残る。
			if let Err(error) = added {
				failure = Some(error);
				continue;
			}

			for family in face.families {
				if !families.contains(&family) {
					families.push(family);
				}
			}
		}

		match failure {
			Some(error) if families.is_empty() => Err(error),
			_ => Ok(families),
		}
	}
}

impl<M: Measure + 'static> TextSystem for BrowserText<M> {
	/// 段落を行に分ける。結果は計測のキャッシュを共有する。
	fn layout(&mut self, paragraph: &Paragraph, max_width: Option<f32>) -> Rc<dyn TextLayout> {
		let source = Source::new(paragraph);
		let lines = break_lines(&source, &self.measure, max_width);

		Rc::new(BrowserLayout {
			text: source.text,
			paragraph: paragraph.clone(),
			lines,
			measure: self.measure.clone(),
		})
	}

	/// 行ごとに範囲を避けて配置する。
	fn layout_around(
		&mut self,
		paragraph: &Paragraph,
		width: f32,
		exclusions: &[Exclusion],
	) -> Rc<dyn TextLayout> {
		let source = Source::new(paragraph);
		let lines = break_lines_around(&source, &self.measure, width, exclusions);

		Rc::new(BrowserLayout {
			text: source.text,
			paragraph: paragraph.clone(),
			lines,
			measure: self.measure.clone(),
		})
	}

	/// 書体を加え、`font-family` に書ける名前を返す。
	///
	/// 空のバイト列は、ブラウザが後からフォントの準備を終えた合図として扱う。このとき計測結果を
	/// 捨てるだけで、文字の再配置は呼び出した Engine が行う。
	fn register_font(&mut self, bytes: Vec<u8>) -> Result<Vec<String>, String> {
		if bytes.is_empty() {
			self.measure.clear();
			return Ok(Vec::new());
		}

		self.install(0, &bytes)
	}

	/// 空の素材は読み込み完了の合図とは区別し、登録に失敗したら追加分だけを戻す。
	fn register_font_asset(
		&mut self,
		key: u32,
		bytes: Arc<Vec<u8>>,
	) -> Result<Vec<String>, String> {
		let result = self.install(key, &bytes);

		if result.is_err() {
			self.measure.release_fonts(&[key]);
		}

		result
	}

	/// `@font-face` を登録し、失敗したら追加分だけを戻す。
	fn register_font_face(
		&mut self,
		key: u32,
		face: &FontFace,
		source: FontFaceSource<'_>,
	) -> Result<(), String> {
		let result = match source {
			FontFaceSource::Data(bytes) => self.install_face(key, face, bytes),
			FontFaceSource::Local(name) => self.measure.add_face(key, face, None, &[], name),
		};

		if result.is_err() {
			self.measure.release_fonts(&[key]);
		}

		result
	}

	/// 素材に含まれる別名とすべての太さを登録番号でまとめて取り除く。
	fn release_font_assets(&mut self, keys: &[u32]) {
		self.measure.release_fonts(keys);
	}

	/// 計測結果を捨てる。
	fn trim(&mut self) {
		self.measure.clear();
	}
}
