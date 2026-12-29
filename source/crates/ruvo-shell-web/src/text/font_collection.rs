//! 複数の書体をまとめたフォントファイル(TTC と OTC)を、1書体ずつのファイルに分ける。
//!
//! ブラウザの `FontFace` には、まとめたファイルの中の書体を選ぶ方法がない。書体ごとに使う
//! 表を集め、単独のフォントとして組み直して渡す。

use ruvo_platform::msg;
use std::borrow::Cow;

use ttf_parser::{RawFace, Tag};

/// 1ファイルに入る書体の上限。
const MAX_FACES: u32 = 64;

/// 分けた後の大きさの合計の上限。
///
/// 書体や表は同じ範囲を共有でき、分けると指された数だけ写すことになる。壊れた小さな
/// ファイルでメモリを使い切らないよう、写す前に調べる。日本語の書体を10個まとめた
/// 実在のファイルで、合計は約 164 MB になる。
const MAX_TOTAL_LENGTH: usize = 256 * 1024 * 1024;

/// ファイルの先頭にある、版と表の数などの長さ。
const HEADER_LENGTH: usize = 12;

/// 表の名前、検査値、位置、長さを並べた1件の長さ。
const RECORD_LENGTH: usize = 16;

/// 調べ終えた、1つ以上の書体を持つファイル。
pub struct FontParts<'a> {
	bytes: &'a [u8],
	/// まとめたファイルの書体。単独のファイルなら空。
	faces: Vec<RawFace<'a>>,
}

impl<'a> FontParts<'a> {
	/// 書体の数と大きさを調べる。中身はまだ写さない。
	pub fn read(bytes: &'a [u8]) -> Result<Self, String> {
		let count = ttf_parser::fonts_in_collection(bytes);

		if count.is_some_and(|count| count == 0 || count > MAX_FACES) {
			return Err(msg!("font.faces", MAX_FACES));
		}

		let faces = (0..count.unwrap_or(0))
			.map(|index| RawFace::parse(bytes, index).map_err(|error| error.to_string()))
			.collect::<Result<Vec<_>, _>>()?;
		let total = faces
			.iter()
			.map(rebuilt_length)
			.fold(0, usize::saturating_add);

		if total > MAX_TOTAL_LENGTH {
			return Err(msg!("font.split", MAX_TOTAL_LENGTH));
		}

		Ok(Self { bytes, faces })
	}

	/// 書体の数を返す。
	pub fn count(&self) -> u32 {
		self.faces.len().max(1) as u32
	}

	/// 1つの書体だけのファイルを作る。単独のファイルなら、渡された内容をそのまま返す。
	///
	/// 同時に持つ量を抑えるため、呼ぶ側は使い終えてから次の書体を求める。
	pub fn build(&self, index: u32) -> Result<Cow<'a, [u8]>, String> {
		match self.faces.get(index as usize) {
			Some(face) => rebuild(self.bytes, face).map(Cow::Owned),
			None => Ok(Cow::Borrowed(self.bytes)),
		}
	}
}

/// 組み直した後の大きさを、写さずに求める。
fn rebuilt_length(face: &RawFace<'_>) -> usize {
	let tables = face
		.table_records
		.into_iter()
		.map(|record| (record.length as usize).saturating_add(3) / 4 * 4);
	let directory = HEADER_LENGTH + usize::from(face.table_records.len()) * RECORD_LENGTH;

	tables.fold(directory, usize::saturating_add)
}

/// 1つの書体が使う表だけを持つファイルを作る。
///
/// 名前で表を引き直すと、同じ名前の表が並ぶ壊れたファイルで、調べた大きさと写す大きさが
/// ずれる。そのため、記録にある位置と長さから直接切り出す。
fn rebuild(bytes: &[u8], face: &RawFace<'_>) -> Result<Vec<u8>, String> {
	let records: Vec<_> = face.table_records.into_iter().collect();
	let is_cff = records
		.iter()
		.any(|record| [*b"CFF ", *b"CFF2"].contains(&record.tag.to_bytes()));
	let mut offset = HEADER_LENGTH + records.len() * RECORD_LENGTH;
	let mut directory = header(is_cff, records.len());
	let mut body = Vec::new();

	for record in records {
		let start = record.offset as usize;
		let table = start
			.checked_add(record.length as usize)
			.and_then(|end| bytes.get(start..end))
			.ok_or_else(|| msg!("font.table", tag_name(record.tag)))?;
		let padded = table.len().next_multiple_of(4);

		directory.extend(record.tag.to_bytes());
		directory.extend(record.check_sum.to_be_bytes());
		directory.extend((offset as u32).to_be_bytes());
		directory.extend((table.len() as u32).to_be_bytes());

		body.extend(table);
		body.resize(body.len() + padded - table.len(), 0);
		offset += padded;
	}

	directory.extend(body);
	Ok(directory)
}

/// ファイルの先頭を作る。表の数に続く3つの値は、二分探索のために決められた計算の結果。
fn header(is_cff: bool, count: usize) -> Vec<u8> {
	let version = if is_cff { *b"OTTO" } else { [0, 1, 0, 0] };
	let count = count as u16;
	let selector = count.checked_ilog2().unwrap_or(0) as u16;
	let range = (1u16 << selector).saturating_mul(RECORD_LENGTH as u16);
	let rest = count
		.saturating_mul(RECORD_LENGTH as u16)
		.saturating_sub(range);
	let fields = [count, range, selector, rest].map(u16::to_be_bytes);

	[&version[..], &fields.concat()].concat()
}

/// 表の名前を、文章に入れられる形にする。
fn tag_name(tag: Tag) -> String {
	String::from_utf8_lossy(&tag.to_bytes()).into_owned()
}
