//! 共有ライブラリが端末で読み込めるかの検査を担当する。
//!
//! 主な機能
//! - CPU の種類の確認
//! - 16 KB ページで読み込める整列になっているかの確認
//!
//! 整列が足りないライブラリは、16 KB ページの端末で起動時に読み込めない。ビルド時に見つける。

use crate::{Abi, PAGE_SIZE};

/// 読み込む区画を表すプログラムヘッダーの種類。
const PT_LOAD: u32 = 1;

/// 64ビットのプログラムヘッダー1つの大きさ。
const HEADER_SIZE: usize = 56;

/// 使えない理由を返す。使えるなら `Ok`。
pub fn check(bytes: &[u8], abi: Abi) -> Result<(), String> {
	let broken = || "Not an Android shared library".to_owned();

	// 先頭の印、64ビット、リトルエンディアンを確かめる。
	if !bytes.starts_with(b"\x7fELF\x02\x01") {
		return Err(broken());
	}

	if u16::from_le_bytes(field(bytes, 18).ok_or_else(broken)?) != abi.elf_machine() {
		return Err(format!("Not a library for {}", abi.android_name()));
	}

	let offset = u64::from_le_bytes(field(bytes, 32).ok_or_else(broken)?);
	let offset = usize::try_from(offset).map_err(|_| broken())?;
	let count = u16::from_le_bytes(field(bytes, 56).ok_or_else(broken)?);

	for index in 0..usize::from(count) {
		let header = index
			.checked_mul(HEADER_SIZE)
			.and_then(|start| start.checked_add(offset))
			.ok_or_else(broken)?;
		let kind = u32::from_le_bytes(field(bytes, header).ok_or_else(broken)?);
		let align = u64::from_le_bytes(field(bytes, header + 48).ok_or_else(broken)?);

		if kind == PT_LOAD && !align.is_multiple_of(PAGE_SIZE) {
			return Err(format!(
				"16 KB pages are not supported (alignment is {align} bytes). Pass -Wl,-z,max-page-size=16384 to the linker"
			));
		}
	}

	Ok(())
}

/// 指定した位置から固定長のバイト列を読む。範囲外なら `None`。
fn field<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
	bytes.get(offset..)?.first_chunk().copied()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 区画が1つだけの、最小の ELF を作る。
	fn library(machine: u16, align: u64) -> Vec<u8> {
		let mut bytes = vec![0; 64 + HEADER_SIZE];

		bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
		bytes[18..20].copy_from_slice(&machine.to_le_bytes());
		bytes[32..40].copy_from_slice(&64u64.to_le_bytes());
		bytes[56..58].copy_from_slice(&1u16.to_le_bytes());
		bytes[64..68].copy_from_slice(&PT_LOAD.to_le_bytes());
		bytes[112..120].copy_from_slice(&align.to_le_bytes());
		bytes
	}

	/// 16 KB 以上の整列だけを受け付ける。
	#[test]
	fn requires_16_kb_alignment() {
		assert_eq!(check(&library(183, 0x4000), Abi::Arm64), Ok(()));
		assert_eq!(check(&library(183, 0x10000), Abi::Arm64), Ok(()));
		let error = check(&library(183, 0x1000), Abi::Arm64).unwrap_err();

		assert!(error.contains("4096"), "{error}");
	}

	/// 違う CPU 向けのものと、壊れたファイルを拒否する。
	#[test]
	fn rejects_other_files() {
		assert!(check(&library(62, 0x4000), Abi::Arm64).is_err());
		assert!(check(&library(183, 0x4000)[..80], Abi::Arm64).is_err());
		assert!(check(b"\x7fELF", Abi::Arm64).is_err());
		let mut far = library(183, 0x4000);

		far[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
		assert!(check(&far, Abi::Arm64).is_err());
	}
}
