//! フォントファイルから、CSS で選ぶための情報を読む。
//!
//! ブラウザはフォントに含まれる書体の名前を教えない。他のホストと同じく、ファイルの中の
//! 名前を `font-family` に書けるように、ここで読み取る。

use ruvo_platform::msg;
use ttf_parser::{Face, Tag, name_id};

/// ブラウザに登録するときに使う、書体の説明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFile {
	/// `font-family` に書ける名前。日本語の名前など、言語ごとの別名を含む。
	pub families: Vec<String>,
	/// CSS の `font-weight` の値。可変フォントでは `100 900` のような範囲。
	pub weight: String,
	pub italic: bool,
}

impl FontFile {
	/// ファイルの `index` 番目の書体を読む。フォントとして読めないか、名前がなければ理由を返す。
	pub fn parse(bytes: &[u8], index: u32) -> Result<Self, String> {
		let face = Face::parse(bytes, index).map_err(|error| error.to_string())?;
		// 太さごとに書体名を分けた古い名前より、まとまり全体の名前を優先する。
		let mut families = names(&face, name_id::TYPOGRAPHIC_FAMILY);

		if families.is_empty() {
			families = names(&face, name_id::FAMILY);
		}

		if families.is_empty() {
			return Err(msg!("font.no_name").to_owned());
		}

		let axes = face.variation_axes();
		let range = axes
			.into_iter()
			.find(|axis| axis.tag == Tag::from_bytes(b"wght"));
		let weight = match range {
			Some(axis) => format!("{} {}", axis.min_value, axis.max_value),
			None => face.weight().to_number().to_string(),
		};

		Ok(Self {
			families,
			weight,
			italic: face.is_italic() || face.is_oblique(),
		})
	}
}

/// 指定した種類の名前を、重複を除いて集める。
fn names(face: &Face<'_>, id: u16) -> Vec<String> {
	let mut found = Vec::new();

	for name in face.names().into_iter().filter(|name| name.name_id == id) {
		if let Some(name) = name.to_string().filter(|name| !name.is_empty())
			&& !found.contains(&name)
		{
			found.push(name);
		}
	}

	found
}

/// 書体の名前を CSS の文字列にする。
pub fn css_string(name: &str) -> String {
	let mut quoted = String::from("\"");

	for character in name.chars() {
		match character {
			'"' | '\\' => quoted.extend(['\\', character]),
			// 改行などは CSS の文字列に直接書けない。
			character if character.is_control() => {
				quoted.push_str(&format!("\\{:x} ", u32::from(character)));
			}
			character => quoted.push(character),
		}
	}

	quoted.push('"');
	quoted
}
