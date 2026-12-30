//! フォントファイルの内容を単位に登録し、同じ書体と代替候補が増え続けないようにする。

use std::sync::Arc;

use parley::GenericFamily;
use parley::fontique::{
	Blob, Collection, FontInfoOverride, FontStyle, FontWeight, FontWidth, Script, UnicodeRangeSet,
};
use ruvo_platform::{FontFace, FontFaceSource, TextSystem, msg};

use super::ParleyText;

/// 足したフォントを、OSのフォントにない文字の候補にする文字体系。
const FALLBACK_SCRIPTS: [&[u8; 4]; 8] = [
	b"Latn", b"Hira", b"Kana", b"Hani", b"Hang", b"Cyrl", b"Grek", b"Zyyy",
];

/// ファイル本体は Fontique のコレクションと共有する。番号 0 は直接登録した書体。
pub(super) struct Registered {
	data: Blob<u8>,
	names: Vec<String>,
	owners: Vec<u32>,
	/// `@font-face` で登録したときの指定。
	face: Option<FontFace>,
}

impl ParleyText {
	/// 書体名ではなくファイルの中身で比べる。TTC や同名の別ウェイトを除外しない。
	pub(super) fn register(
		&mut self,
		key: u32,
		bytes: Arc<Vec<u8>>,
	) -> Result<Vec<String>, String> {
		if let Some(file) = self
			.registered
			.iter_mut()
			.find(|file| file.face.is_none() && file.data.data() == bytes.as_slice())
		{
			if !file.owners.contains(&key) {
				file.owners.push(key);
			}

			return Ok(file.names.clone());
		}

		let data = Blob::new(bytes);
		let names = install(&mut self.fonts.collection, data.clone())?;

		self.registered.push(Registered {
			data,
			names: names.clone(),
			owners: vec![key],
			face: None,
		});
		Ok(names)
	}

	/// `@font-face` の書体を別名で登録する。文字の代替候補には加えない。
	pub(super) fn register_face(
		&mut self,
		key: u32,
		face: &FontFace,
		source: FontFaceSource<'_>,
	) -> Result<(), String> {
		let data = match source {
			FontFaceSource::Data(bytes) => Blob::new(bytes.clone()),
			FontFaceSource::Local(name) => self.local_font(name, face)?,
		};

		install_face(&mut self.fonts.collection, data.clone(), face)?;
		self.registered.push(Registered {
			data,
			names: Vec::new(),
			owners: vec![key],
			face: Some(face.clone()),
		});
		Ok(())
	}

	/// `local()` の名前の書体のうち、指定の太さと傾きに近いファイルを読む。名前は書体名で探す。
	fn local_font(&mut self, name: &str, face: &FontFace) -> Result<Blob<u8>, String> {
		let missing = || format!("local(\"{name}\") is not installed");
		let family = (self.fonts.collection.family_by_name(name)).ok_or_else(missing)?;
		let style = match face.italic {
			Some(true) => FontStyle::Italic,
			_ => FontStyle::Normal,
		};
		let weight =
			(face.weight).map_or(FontWeight::NORMAL, |(low, _)| FontWeight::new(low.into()));
		let font = (family.match_index(FontWidth::NORMAL, style, weight, false))
			.and_then(|index| family.fonts().get(index))
			.ok_or_else(missing)?;

		font.load(Some(&mut self.fonts.source_cache))
			.ok_or_else(missing)
	}

	/// 最後の参照が消えたら、OS の書体を維持したまま登録順に一覧と代替候補を作り直す。
	pub(super) fn release(&mut self, keys: &[u32]) {
		let count = self.registered.len();

		self.registered.retain_mut(|file| {
			file.owners.retain(|key| *key == 0 || !keys.contains(key));
			!file.owners.is_empty()
		});

		if count == self.registered.len() {
			return;
		}

		self.trim();
		self.fonts.collection.clear();

		for file in &self.registered {
			// 登録済みの不変のデータだけなので、以前と同じ書体を取り出せる。
			let collection = &mut self.fonts.collection;
			let _ = match &file.face {
				Some(face) => install_face(collection, file.data.clone(), face),
				None => install(collection, file.data.clone()).map(drop),
			};
		}
	}
}

/// ファイル内の書体を、`@font-face` の別名と指定で登録する。
///
/// まとめたファイル (TTC) は、書体ごとの太さと傾きが失われないように名前だけを置き換える。
fn install_face(
	collection: &mut Collection,
	bytes: Blob<u8>,
	face: &FontFace,
) -> Result<(), String> {
	let single = !bytes.data().starts_with(b"ttcf");
	let range = (!face.unicode_range.is_empty())
		.then(|| UnicodeRangeSet::new(face.unicode_range.iter().map(|&(low, high)| low..=high)));
	// 太さの範囲は可変フォントのためのもので、ファイルの軸に任せる。
	let weight = (face.weight)
		.filter(|(low, high)| single && low == high)
		.map(|(low, _)| FontWeight::new(low.into()));
	let style = (face.italic.filter(|_| single)).map(|italic| match italic {
		true => FontStyle::Italic,
		false => FontStyle::Normal,
	});
	let info = FontInfoOverride {
		family_name: Some(&face.family),
		weight,
		style,
		unicode_range: range.as_ref(),
		..FontInfoOverride::default()
	};

	if collection.register_fonts(bytes, Some(info)).is_empty() {
		return Err(msg!("font.unreadable").to_owned());
	}

	Ok(())
}

/// ファイル内の全書体を登録し、名前の一覧を返す。
fn install(collection: &mut Collection, bytes: Blob<u8>) -> Result<Vec<String>, String> {
	let added = collection.register_fonts(bytes, None);

	if added.is_empty() {
		return Err(msg!("font.unreadable").to_owned());
	}

	let families: Vec<_> = added.iter().map(|(family, _)| *family).collect();

	for script in FALLBACK_SCRIPTS {
		let script = Script::from_bytes(*script);

		// 先に OS の候補を引いておく。空の一覧へ足すと、OS の候補が二度と調べられなくなる。
		let _ = collection.fallback_families(script).count();

		collection.append_fallbacks(script, families.iter().copied());
	}

	// OS に書体がない環境でだけ、総称にも足す。OS の書体があるときに足すと、
	// 既定の書体 (sans-serif) が足した書体に置き換わる。
	if collection
		.generic_families(GenericFamily::SansSerif)
		.next()
		.is_none()
	{
		for generic in [GenericFamily::SansSerif, GenericFamily::SystemUi] {
			collection.append_generic_families(generic, families.iter().copied());
		}
	}

	let mut names = Vec::new();

	for family in families {
		names.extend(collection.family_name(family).map(str::to_owned));
	}

	Ok(names)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 画像比較用の自作フォント。OS に入っている書体には依存しない。
	const FONT: &[u8] = include_bytes!("../../ruvo-render-cpu/tests/golden/ruvo-test.ttf");

	/// 配置から得た描画命令が、指定したファイルの字形を使ったかを調べる。
	fn uses_font(text: &mut ParleyText, name: &str, bytes: &[u8]) -> bool {
		use ruvo_platform::{Command, Paragraph, Point, Span, TextAlign, TextStyle};

		let paragraph = Paragraph {
			spans: vec![Span {
				text: "HOA".into(),
				style: TextStyle {
					family: format!("\"{name}\"").into(),
					..TextStyle::default()
				},
			}],
			align: TextAlign::Start,
			rtl: false,
			wrap: true,
			ellipsis: false,
			max_lines: None,
			tabs: ruvo_platform::Tabs::default(),
			boxes: Vec::new(),
		};
		let mut commands = Vec::new();

		text.layout(&paragraph, None)
			.draw(Point::default(), &mut commands);
		commands.iter().any(|command| {
			matches!(command,
				Command::Glyphs(run) if run.font.bytes.as_ref().as_ref() == bytes
			)
		})
	}

	/// かなのないフォントを足しても、OS の書体で出ていた文字は変わらない。
	#[test]
	fn registration_keeps_system_fonts_for_other_text() {
		use ruvo_platform::{Command, Paragraph, Point, Span, TextAlign, TextStyle};

		/// 既定の書体で配置し、使われた書体と字形の番号を並べる。
		fn drawn(text: &mut ParleyText, source: &str) -> Vec<(usize, u32)> {
			let paragraph = Paragraph {
				spans: vec![Span {
					text: source.into(),
					style: TextStyle::default(),
				}],
				align: TextAlign::Start,
				rtl: false,
				wrap: true,
				ellipsis: false,
				max_lines: None,
				tabs: ruvo_platform::Tabs::default(),
				boxes: Vec::new(),
			};
			let mut commands = Vec::new();

			text.layout(&paragraph, None)
				.draw(Point::default(), &mut commands);
			commands
				.iter()
				.filter_map(|command| match command {
					Command::Glyphs(run) => Some(run),
					_ => None,
				})
				.flat_map(|run| {
					let size = run.font.bytes.as_ref().as_ref().len();

					run.glyphs.iter().map(move |glyph| (size, glyph.id))
				})
				.collect()
		}

		let samples = ["HOA", "の", "デモ", "View・Text", "漢字。"];
		let mut text = ParleyText::new();
		let before: Vec<_> = samples.map(|sample| drawn(&mut text, sample)).into();

		text.register_font(FONT.to_vec()).unwrap();

		for (sample, before) in samples.iter().zip(before) {
			assert_eq!(drawn(&mut text, sample), before, "{sample}");
		}
	}

	/// 登録を繰り返しても、ファイル本体も書体も追加されない。
	#[test]
	fn direct_registration_is_idempotent() {
		let mut text = ParleyText::new();

		let names = text.register_font(FONT.to_vec()).unwrap();

		assert_eq!(names.len(), 1);

		for _ in 0..100 {
			assert_eq!(text.register_font(FONT.to_vec()).unwrap(), names);
			text.trim();
		}

		let family = text.fonts.collection.family_by_name(&names[0]).unwrap();

		assert_eq!(family.fonts().len(), 1);
		assert_eq!(text.registered.len(), 1);
		assert_eq!(text.registered[0].owners, [0]);
	}

	/// 差し替え・削除時には古い素材の参照を解き、直接登録した書体を残す。
	#[test]
	fn removal_preserves_host_fonts_and_releases_bytes() {
		let mut text = ParleyText::new();
		let first = Arc::new(FONT.to_vec());
		let mut second = FONT.to_vec();

		second.push(0);
		let initial = text.register_font_asset(1, first.clone()).unwrap();

		assert!(uses_font(&mut text, &initial[0], &first));
		assert!(Arc::strong_count(&first) > 1);
		assert!(text.register_font_asset(2, Arc::new(vec![])).is_err());
		assert_eq!(text.registered.len(), 1);
		text.register_font_asset(3, Arc::new(second.clone()))
			.unwrap();
		text.release_font_assets(&[1]);
		assert_eq!(Arc::strong_count(&first), 1);
		assert_eq!(text.registered.len(), 1);
		assert_eq!(text.registered[0].data.data(), second);
		assert!(uses_font(&mut text, &initial[0], &second));
		let names = text.register_font(second).unwrap();
		text.release_font_assets(&[3]);
		assert_eq!(text.registered[0].owners, [0]);
		assert!(text.fonts.collection.family_by_name(&names[0]).is_some());
	}

	/// 同じ内容を複数の番号で使っても、最後の番号を外すまで有効にする。
	#[test]
	fn release_only_the_last_owner() {
		let mut text = ParleyText::new();

		let names = text
			.register_font_asset(1, Arc::new(FONT.to_vec()))
			.unwrap();

		text.register_font_asset(2, Arc::new(FONT.to_vec()))
			.unwrap();
		text.release_font_assets(&[1]);
		assert!(text.fonts.collection.family_by_name(&names[0]).is_some());
		text.release_font_assets(&[2]);
		assert!(text.fonts.collection.family_by_name(&names[0]).is_none());
	}
}
