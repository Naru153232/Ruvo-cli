//! Engine が持つ読み取り専用の素材。別スレッドでの展開でも同じバイト列を参照する。

use std::borrow::Borrow;
use std::ops::Deref;
use std::sync::Arc;

/// 同じ中身の素材を同じものとして扱う。ファイル名やバイト列のアドレスには依存しない。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AssetBytes(Arc<Vec<u8>>);

impl From<Vec<u8>> for AssetBytes {
	/// Engine が受け取った領域を移す。バイト列を複製しない。
	fn from(bytes: Vec<u8>) -> Self {
		Self(Arc::new(bytes))
	}
}

impl From<&[u8]> for AssetBytes {
	/// 通信など呼び出し中しか借りられない中身を、後で使うときだけ複製する。
	fn from(bytes: &[u8]) -> Self {
		Self::from(bytes.to_vec())
	}
}

impl Deref for AssetBytes {
	type Target = [u8];

	/// 画像や動画の読み取りに使う。
	fn deref(&self) -> &[u8] {
		&self.0
	}
}

impl Borrow<[u8]> for AssetBytes {
	/// 未登録の素材を複製する前に、借りたバイト列のまま検索できるようにする。
	fn borrow(&self) -> &[u8] {
		self
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 元のバイト列を複製せずに受け渡し、最後の参照を手放すと解放される。
	#[test]
	fn shares_the_original_storage() {
		let data = vec![7; 1024];
		let original = data.as_ptr();
		let file = AssetBytes::from(data);
		let worker = file.clone();
		let weak = Arc::downgrade(&file.0);

		drop(file);
		assert_eq!(worker.as_ptr(), original);
		drop(worker);
		assert!(weak.upgrade().is_none());
	}
}
