//! 配布版に同梱する CSS と画像から、見た目を変えない部分を取り除く。
//!
//! CSS の値は Engine が解釈するので、印字し直さずにコメントと空白だけを削る。
//! 画像は画素を変えず、表示に使わない情報の区画だけを外す。新しい依存は足さない。

use ruvo_protocol::Asset;

/// PNG の先頭の 8 バイト。
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// 表示に使わない PNG の区画。色、向き、アニメーションの区画は含めない。
const PNG_UNUSED: [&[u8]; 4] = [b"tEXt", b"zTXt", b"iTXt", b"tIME"];

/// `/*! */` のほかのコメントと、余分な空白を取り除く。文字列、引用符のない `url()`、エスケープは変えない。
pub fn css(source: &str) -> String {
	let mut output = String::with_capacity(source.len());
	let mut rest = source;
	// 次の文字の前に空白が必要かもしれないことを覚える。
	let mut space = false;

	while let Some(first) = rest.chars().next() {
		if let Some(body) = rest.strip_prefix("/*") {
			let end = body.find("*/").map_or(rest.len(), |end| end + 4);

			// 再配布の条件になる表記は残す。
			if body.starts_with('!') {
				output.push_str(&rest[..end]);
			}

			rest = &rest[end..];
			// 前後がつながると別の語になるので、空白がない場所には空のコメントを残す。
			let joined = !space
				&& output.chars().last().is_some_and(|c| !separates(c))
				&& rest
					.chars()
					.next()
					.is_some_and(|c| !c.is_ascii_whitespace() && !separates(c));

			if joined {
				output.push_str("/**/");
			}

			continue;
		}

		if first.is_ascii_whitespace() {
			space = true;
			rest = &rest[1..];
			continue;
		}

		// `{` `}` `;` `,` の前後の空白は意味を持たない。
		if space && !separates(first) && output.chars().last().is_some_and(|c| !separates(c)) {
			output.push(' ');
		}

		space = false;

		if first == '}' && output.ends_with(';') && !output.ends_with("\\;") {
			output.pop();
		}

		let length = token_length(rest);

		output.push_str(&rest[..length]);
		rest = &rest[length..];
	}

	output
}

/// 前後の空白を省ける区切り文字か。
fn separates(c: char) -> bool {
	matches!(c, '{' | '}' | ';' | ',')
}

/// 先頭から、中を変えずに写すまとまりの長さを返す。`rest` は空でないこと。
fn token_length(rest: &str) -> usize {
	let bytes = rest.as_bytes();

	match bytes[0] {
		quote @ (b'"' | b'\'') => closing(bytes, 1, quote),
		b'\\' => escape_length(rest),
		_ => {
			let is_url = bytes.len() >= 4 && bytes[..4].eq_ignore_ascii_case(b"url(");
			let quoted = is_url && rest[4..].trim_start().starts_with(['"', '\'']);

			if is_url && !quoted {
				closing(bytes, 4, b')')
			} else {
				rest.chars().next().map_or(0, char::len_utf8)
			}
		}
	}
}

/// `end` が現れる位置の直後を返す。閉じていなければ最後まで。
fn closing(bytes: &[u8], start: usize, end: u8) -> usize {
	let mut index = start;

	while index < bytes.len() {
		if bytes[index] == b'\\' {
			index += 2;
			continue;
		}

		if bytes[index] == end {
			return index + 1;
		}

		index += 1;
	}

	bytes.len()
}

/// エスケープの長さ。16 進数の後の空白 1 個は区切りなので、一緒に写す。
fn escape_length(rest: &str) -> usize {
	let bytes = rest.as_bytes();
	let digits = bytes[1..]
		.iter()
		.take(6)
		.take_while(|byte| byte.is_ascii_hexdigit())
		.count();

	if digits == 0 {
		return 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
	}

	let mut length = 1 + digits;

	if bytes[length..].starts_with(b"\r\n") {
		length += 2;
	} else if bytes.get(length).is_some_and(u8::is_ascii_whitespace) {
		length += 1;
	}

	length
}

/// 形式に応じて画像の不要な情報を外す。読めない形や対象外の形式は変えない。
pub fn asset(asset: &mut Asset) {
	let smaller = if asset.data.starts_with(PNG_SIGNATURE) {
		png(&asset.data)
	} else if asset.data.starts_with(&[0xff, 0xd8]) {
		jpeg(&asset.data)
	} else {
		None
	};

	if let Some(data) = smaller {
		asset.data = data;
	}
}

/// 文字情報と更新日時の区画を除いた PNG。区画は CRC ごと写す。壊れていれば None。
fn png(data: &[u8]) -> Option<Vec<u8>> {
	let mut output = PNG_SIGNATURE.to_vec();
	let mut rest = data.get(PNG_SIGNATURE.len()..)?;

	while !rest.is_empty() {
		let length = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?);
		// 長さ 4、種類 4、本体、CRC 4。
		let total = usize::try_from(length).ok()?.checked_add(12)?;
		let chunk = rest.get(..total)?;
		let kind = &chunk[4..8];

		if !PNG_UNUSED.contains(&kind) {
			output.extend_from_slice(chunk);
		}

		rest = &rest[total..];

		if kind == b"IEND" {
			// 終わりより後ろのデータは、別の仕組みが使うことがあるので残す。
			output.extend_from_slice(rest);
			return Some(output);
		}
	}

	None
}

/// コメントと編集ソフトの情報を除いた JPEG。向きと色の区画は残す。
/// 別の画像を位置で参照する形式と、壊れたデータは None にして変えない。
fn jpeg(data: &[u8]) -> Option<Vec<u8>> {
	let mut output = data.get(..2)?.to_vec();
	let mut rest = data.get(2..)?;

	loop {
		let [0xff, marker, high, low, ..] = *rest else {
			return None;
		};

		// 画素の圧縮データが始まったら、残りはそのまま写す。
		if marker == 0xda {
			output.extend_from_slice(rest);
			return Some(output);
		}

		// 長さを持たない印と埋め草は扱わず、画像全体を変えない。
		if matches!(marker, 0x01 | 0xd0..=0xd9 | 0xff) {
			return None;
		}

		let length = usize::from(u16::from_be_bytes([high, low]));

		if length < 2 {
			return None;
		}

		let segment = rest.get(..length + 2)?;

		// MPF は後ろの画像を位置で指すので、区画を外すとずれる。
		if marker == 0xe2 && segment[4..].starts_with(b"MPF\0") {
			return None;
		}

		// 0xfe はコメント、0xed は APP13(編集ソフトの情報)。
		if !matches!(marker, 0xfe | 0xed) {
			output.extend_from_slice(segment);
		}

		rest = &rest[segment.len()..];
	}
}
