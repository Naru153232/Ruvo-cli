//! 同じ画像を複数の要素が使うときに、一度の展開で全要素に画素を渡す。

use std::borrow::Borrow;
use std::collections::BTreeMap;

use ruvo_platform::{AssetBytes, ImageId, Size};

use crate::CpuRenderer;

/// 描画側に渡す前にためる画素の合計の上限。超えた分は、見えるときに展開し直す。
const BATCH_BYTES: usize = 96 * 1024 * 1024;

/// 上から行順に並べた、アルファ乗算済みの RGBA8。
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedImage {
	pub width: u16,
	pub height: u16,
	pub pixels: Vec<u8>,
	/// 縮める前の、向きを補正した大きさ。配置にはこちらを使う。
	pub natural: Size,
}

impl From<&ruvo_platform::CameraFrame> for DecodedImage {
	/// 撮影用のプレビューを閉じた後も、描画中の画像は画素を保持する。
	fn from(frame: &ruvo_platform::CameraFrame) -> Self {
		Self {
			width: frame.width(),
			height: frame.height(),
			pixels: frame.pixels().to_vec(),
			natural: Size {
				width: frame.width().into(),
				height: frame.height().into(),
			},
		}
	}
}

/// 別の要素と共有する場合も、結果の通知は依頼順に 1 件ずつ行う。
enum Load {
	/// 展開し直すためのファイルも渡す。元のデータがない画像では `None`。
	Ready(Result<DecodedImage, String>, Option<AssetBytes>),
	Shared(usize),
}

/// 同じホストで描画側への引き渡しを待っている画像。画面をまたいでファイルを残さない。
#[derive(Default)]
pub struct ImageBatch {
	/// 圧縮データ全体で照合する。None は、この回の展開が失敗したもの。
	known: BTreeMap<AssetBytes, Option<usize>>,
	loads: Vec<(ImageId, Load)>,
	/// たまっている画素のバイト数。
	bytes: usize,
}

impl ImageBatch {
	/// 同じ縮小上限と色空間の依頼をまとめる。写真の向きはデータに含まれる。
	pub fn decode(
		&mut self,
		id: ImageId,
		data: impl Borrow<[u8]> + Into<AssetBytes>,
		decode: impl FnOnce(&[u8]) -> Option<DecodedImage>,
	) -> bool {
		if let Some(previous) = self.known.get(data.borrow()) {
			if let Some(index) = previous {
				self.loads.push((id, Load::Shared(*index)));
			}

			return previous.is_some();
		}

		let image = decode(data.borrow());
		let index = image.as_ref().map(|_| self.loads.len());
		let file: AssetBytes = data.into();

		self.known.insert(file.clone(), index);

		if let Some(mut image) = image {
			// 一度に多くの写真を頼まれても、全部の画素を同時には持たない。
			if self.bytes + image.pixels.len() > BATCH_BYTES {
				image.pixels = Vec::new();
			}

			self.push_shared([id], Ok(image), Some(file));
		}

		index.is_some()
	}

	/// カメラの画素など、あらかじめ結果が決まった画像を受け取る。
	pub fn push(&mut self, id: ImageId, result: Result<DecodedImage, String>) {
		self.push_shared([id], result, None);
	}

	/// 別スレッドで展開した結果を、まだ待っている要素にだけ渡す。
	/// `file` があれば、描画側が見せる大きさに合わせて展開し直せる。
	pub fn push_shared(
		&mut self,
		ids: impl IntoIterator<Item = ImageId>,
		result: Result<DecodedImage, String>,
		file: Option<AssetBytes>,
	) {
		let mut ids = ids.into_iter();
		let Some(first) = ids.next() else {
			return;
		};
		let index = self.loads.len();

		self.bytes += result.as_ref().map_or(0, |image| image.pixels.len());
		self.loads.push((first, Load::Ready(result, file)));
		self.loads.extend(ids.map(|id| (id, Load::Shared(index))));
	}

	/// Engine に知らせる結果がないかを返す。
	pub fn is_empty(&self) -> bool {
		self.loads.is_empty()
	}

	/// 画素を描画側に移す。2 件目からは画素を比較し直さずに同じ領域を参照する。
	pub fn install(
		self,
		renderer: &mut CpuRenderer,
		invalid: impl Fn() -> String,
	) -> Vec<(ImageId, Result<Size, String>)> {
		drop(self.known);
		let mut results: Vec<(ImageId, Result<Size, String>)> =
			Vec::with_capacity(self.loads.len());

		for (id, load) in self.loads {
			let result = match load {
				Load::Ready(result, file) => result.and_then(|image| {
					let natural = image.natural;

					renderer
						.install_image(id, image, file)
						.then_some(natural)
						.ok_or_else(&invalid)
				}),
				Load::Shared(index) => {
					let (source, result) = &results[index];

					result.clone().and_then(|size| {
						renderer
							.share_image(*source, id)
							.then_some(size)
							.ok_or_else(&invalid)
					})
				}
			};

			results.push((id, result));
		}

		renderer.release_hidden();
		results
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::sync::Arc;

	/// 撮影画像の解放後も行順と寸法を保つ。
	#[test]
	fn keeps_frame_pixels_after_capture() {
		let pixels = vec![127, 0, 0, 255, 0, 127, 0, 255];
		let frame = ruvo_platform::CameraFrame::new(1, 2, pixels.clone()).unwrap();
		let image = DecodedImage::from(&frame);

		drop(frame);
		assert_eq!((image.width, image.height), (1, 2));
		assert_eq!((image.natural.width, image.natural.height), (1.0, 2.0));
		assert_eq!(image.pixels, pixels);
	}

	/// 1 画素の画像を作る。配置用の大きさは画素と区別できる値にする。
	fn picture(color: u8) -> DecodedImage {
		DecodedImage {
			width: 1,
			height: 1,
			pixels: vec![color, 0, 0, 255],
			natural: Size {
				width: 8.0,
				height: 8.0,
			},
		}
	}

	/// 依頼の順番を変えず、解放は要素ごとにできる。更新後の中身は改めて展開する。
	#[test]
	fn shares_pixels_until_the_last_release() {
		let mut batch = ImageBatch::default();
		let mut renderer = CpuRenderer::new();

		assert!(batch.decode(1, AssetBytes::from(vec![1]), |_| Some(picture(1))));
		assert!(batch.decode(2, AssetBytes::from(vec![2]), |_| Some(picture(2))));
		assert!(batch.decode(3, [1].as_slice(), |_| panic!("二重の展開")));
		let results = batch.install(&mut renderer, String::new);

		assert_eq!(results, [1, 2, 3].map(|id| (id, Ok(picture(1).natural))));
		assert!(Arc::ptr_eq(&renderer.images[&1], &renderer.images[&3]));
		assert!(!Arc::ptr_eq(&renderer.images[&1], &renderer.images[&2]));
		renderer.remove_image(1);
		assert_eq!(renderer.images[&3].data_as_u8_slice(), picture(1).pixels);
		let only = Arc::downgrade(&renderer.images[&3]);

		renderer.remove_image(3);
		assert!(only.upgrade().is_none());
	}

	/// 展開失敗の再試行は次の回に行う。不正な画素や非同期の失敗は全員に伝える。
	#[test]
	fn shares_failures_without_keeping_them() {
		let mut batch = ImageBatch::default();
		let mut renderer = CpuRenderer::new();

		assert!(!batch.decode(1, b"broken".as_slice(), |_| None));
		assert!(!batch.decode(2, b"broken".as_slice(), |_| panic!("二重の展開")));
		assert!(batch.is_empty());
		batch.push_shared([3, 4], Err("decode".into()), None);
		let mut invalid = picture(1);

		invalid.pixels.clear();
		batch.push_shared([5, 6], Ok(invalid), None);
		let results = batch.install(&mut renderer, || "pixels".into());

		assert_eq!(
			results,
			[
				(3, Err("decode".into())),
				(4, Err("decode".into())),
				(5, Err("pixels".into())),
				(6, Err("pixels".into()))
			]
		);
		assert!(renderer.images.is_empty());
		let mut next = ImageBatch::default();

		assert!(next.decode(7, b"broken".as_slice(), |_| Some(picture(3))));
	}
}
