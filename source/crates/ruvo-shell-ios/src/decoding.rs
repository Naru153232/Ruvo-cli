//! iOS の直列キューで、同じ中身の画像を一度だけ展開する。
//!
//! 待機中は画面側がファイルを持つ。最後の要素が消えたら、キューには弱参照しか残らない。

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Weak};

use ruvo_platform::{AssetBytes, ImageId};

/// キューに渡す仕事。番号は最初の依頼のもので、受取人とは独立に最後まで使う。
pub struct Decode {
	pub token: ImageId,
	pub bytes: Weak<AssetBytes>,
}

/// 展開の上限と色空間が同じ画面内の依頼だけをまとめる。
#[derive(Default)]
pub struct Decoding {
	files: BTreeMap<AssetBytes, ImageId>,
	jobs: HashMap<ImageId, (Arc<AssetBytes>, BTreeSet<ImageId>)>,
	owners: HashMap<ImageId, ImageId>,
}

impl Decoding {
	/// 展開中なら受取人を足す。初めてならキューに渡す仕事を返す。
	pub fn request(
		&mut self,
		id: ImageId,
		bytes: impl Borrow<[u8]> + Into<AssetBytes>,
	) -> Option<Decode> {
		if let Some(&token) = self.files.get(bytes.borrow()) {
			self.jobs.get_mut(&token)?.1.insert(id);
			self.owners.insert(id, token);
			return None;
		}

		// 元の素材が Engine に残っていても、仕事を取り消せば弱参照が切れるようにする。
		let file = Arc::new(bytes.into());
		let task = Decode {
			token: id,
			bytes: Arc::downgrade(&file),
		};

		self.files.insert((*file).clone(), id);
		self.jobs.insert(id, (file, BTreeSet::from([id])));
		self.owners.insert(id, id);
		Some(task)
	}

	/// 1 要素の受け取りを取り消す。ほかの要素が使う展開は続ける。
	pub fn cancel(&mut self, id: ImageId) {
		let Some(token) = self.owners.remove(&id) else {
			return;
		};

		if let Some((_, users)) = self.jobs.get_mut(&token) {
			users.remove(&id);

			if users.is_empty() {
				self.finish(token);
			}
		}
	}

	/// 展開しているファイルを返す。終えた後も、見せる大きさに合わせて展開し直すために使う。
	pub fn file(&self, token: ImageId) -> Option<AssetBytes> {
		self.jobs.get(&token).map(|(file, _)| (**file).clone())
	}

	/// 残っている受取人の番号を依頼順に返す。取り消し後の遅い結果には渡し先がない。
	pub fn finish(&mut self, token: ImageId) -> BTreeSet<ImageId> {
		let Some((file, users)) = self.jobs.remove(&token) else {
			return BTreeSet::new();
		};

		self.files.remove(file.as_ref());

		for id in &users {
			self.owners.remove(id);
		}

		users
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 同じ中身の 100 件では、最初の依頼を解放した後も1回の展開で残りに渡せる。
	#[test]
	fn keeps_the_other_users() {
		let mut decoding = Decoding::default();
		let task = decoding.request(1, b"photo".as_slice()).unwrap();

		for id in 2..=100 {
			assert!(decoding.request(id, b"photo".as_slice()).is_none());
		}

		decoding.cancel(1);
		assert_eq!(&**task.bytes.upgrade().unwrap(), b"photo");
		assert_eq!(&*decoding.file(task.token).unwrap(), b"photo");
		assert_eq!(decoding.finish(task.token), (2..=100).collect());
		assert!(decoding.file(task.token).is_none());
		assert!(task.bytes.upgrade().is_none());
		assert!(decoding.owners.is_empty());
		assert!(decoding.files.is_empty());
		assert!(decoding.jobs.is_empty());
	}

	/// 解放後に同じファイルを載せ直しても古い結果を流用しない。
	#[test]
	fn ignores_cancelled_decodes() {
		let mut decoding = Decoding::default();
		let asset = AssetBytes::from(b"photo".to_vec());
		let old = decoding.request(1, asset.clone()).unwrap();
		let other = decoding.request(2, b"PHOTO".as_slice()).unwrap();

		decoding.cancel(1);
		assert!(old.bytes.upgrade().is_none());
		let fresh = decoding.request(3, asset).unwrap();

		assert!(decoding.finish(old.token).is_empty());
		assert_eq!(decoding.finish(other.token), BTreeSet::from([2]));
		assert_eq!(decoding.finish(fresh.token), BTreeSet::from([3]));
	}
}
