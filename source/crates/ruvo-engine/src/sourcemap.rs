//! 変換後の位置を、元のソースの位置に戻す。エラーの表示だけに使う。

use serde::Deserialize;

#[derive(Deserialize)]
struct SourceMap {
	mappings: String,
}

/// 変換後の行と列(1から数える)に対応する、元の行と列を返す。
pub fn original_position(map: &str, line: u32, column: Option<u32>) -> Option<(u32, u32)> {
	let map: SourceMap = serde_json::from_str(map).ok()?;
	let target = i64::from(column.unwrap_or(1)) - 1;
	let (mut source_line, mut source_column) = (0, 0);
	let mut found = None;

	for (index, group) in map.mappings.split(';').enumerate() {
		let mut generated = 0;

		for segment in group.split(',').filter(|segment| !segment.is_empty()) {
			let fields = decode(segment)?;

			generated += fields.first()?;

			if let [_, _, line_delta, column_delta, ..] = fields[..] {
				source_line += line_delta;
				source_column += column_delta;
			} else {
				continue;
			}

			if index as u32 + 1 == line && (found.is_none() || generated <= target) {
				found = Some((source_line as u32 + 1, source_column as u32 + 1));
			}
		}

		if index as u32 + 1 >= line {
			break;
		}
	}

	found
}

/// Base64 VLQの数の並びを読む。
fn decode(segment: &str) -> Option<Vec<i64>> {
	const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
	let mut values = Vec::new();
	let (mut value, mut shift) = (0i64, 0);

	for byte in segment.bytes() {
		let digit = DIGITS.iter().position(|d| *d == byte)? as i64;

		if shift > 55 {
			return None;
		}

		value |= (digit & 31) << shift;
		shift += 5;

		if digit & 32 == 0 {
			let magnitude = value >> 1;

			values.push(if value & 1 == 1 {
				-magnitude
			} else {
				magnitude
			});
			(value, shift) = (0, 0);
		}
	}

	Some(values)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 行をまたぐ差分と、列が間にある位置を戻せることを確認する。
	#[test]
	fn positions_are_mapped_back() {
		// 1行目: 0列→1行1列。2行目: 0列→3行1列、4列→3行9列。
		let map = r#"{"version":3,"mappings":"AAAA;AAEA,IAAQ"}"#;

		assert_eq!(original_position(map, 1, Some(1)), Some((1, 1)));
		assert_eq!(original_position(map, 2, Some(3)), Some((3, 1)));
		assert_eq!(original_position(map, 2, Some(6)), Some((3, 9)));
		assert_eq!(original_position(map, 9, Some(1)), None);
		assert_eq!(original_position("{}", 1, None), None);
	}
}
