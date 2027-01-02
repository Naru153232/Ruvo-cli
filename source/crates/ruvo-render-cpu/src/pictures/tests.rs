//! 画像を縮める条件、展開し直す条件、手放す条件を確かめる。

use std::cell::RefCell;

use ruvo_platform::{Color, RoundedRect, Transform};

use super::*;
use crate::ImageBatch;

/// 4000 × 2000 の写真を展開したことにし、頼まれた長い辺を記録する。
fn renderer(asked: &Rc<RefCell<Vec<u16>>>) -> CpuRenderer {
	let mut renderer = CpuRenderer::new();
	let asked = asked.clone();

	renderer.set_decoder(Rc::new(move |_, side| {
		asked.borrow_mut().push(side);
		Some(photo(side.min(4000)))
	}));
	renderer
}

/// 長い辺が `side` 画素の、赤い写真を作る。
fn photo(side: u16) -> DecodedImage {
	DecodedImage {
		width: side,
		height: side / 2,
		pixels: [255, 0, 0, 255].repeat(usize::from(side) * usize::from(side / 2)),
		natural: Size {
			width: 4000.0,
			height: 2000.0,
		},
	}
}

/// 番号ごとに違うファイルの写真を、長い辺 2048 画素で渡す。
fn load(renderer: &mut CpuRenderer, id: ImageId) {
	let mut batch = ImageBatch::default();

	assert!(batch.decode(id, AssetBytes::from(vec![id as u8]), |_| Some(photo(2048))));
	assert!(batch.install(renderer, String::new)[0].1.is_ok());
}

/// `id` の写真を、幅 `width` に `zoom` を掛けて見せる画面を作る。
fn scene(id: ImageId, width: f32, zoom: f32) -> Scene {
	let rect = Rect::new(0.0, 0.0, width, width / 2.0);

	Scene {
		size: Size {
			width: 100.0,
			height: 50.0,
		},
		scale: 2.0,
		background: Color::BLACK,
		commands: vec![
			Command::PushTransform(Transform::scale(zoom, zoom)),
			Command::Image {
				id,
				rect,
				clip: RoundedRect::even(rect, 0.0),
			},
			Command::PopTransform,
		],
	}
}

/// 小さく見せる写真は縮めて持ち、広げると元のファイルから展開し直す。戻しても作り直さない。
#[test]
fn follows_the_shown_size() {
	let asked = Rc::default();
	let mut renderer = renderer(&asked);

	load(&mut renderer, 1);
	assert_eq!(
		renderer.draw(&scene(1, 100.0, 1.0)).pixels[..4],
		[255, 0, 0, 255]
	);
	assert_eq!(renderer.images[&1].width(), 256);
	assert!(asked.borrow().is_empty());

	// 物理ピクセルで 1600 必要なので、元の半分を頼む。
	renderer.draw(&scene(1, 100.0, 8.0));
	assert_eq!(*asked.borrow(), [2000]);
	renderer.draw(&scene(1, 100.0, 1.0));
	renderer.draw(&scene(1, 100.0, 8.0));
	assert_eq!(*asked.borrow(), [2000]);

	// 元より大きくは展開しない。
	renderer.draw(&scene(1, 100.0, 100.0));
	renderer.draw(&scene(1, 100.0, 200.0));
	assert_eq!(*asked.borrow(), [2000, 4000]);
}

/// 上限を超えると見えない写真だけを手放し、見えるときに戻す。同じファイルは画素も共有する。
#[test]
fn releases_hidden_pictures_over_the_limit() {
	let asked = Rc::default();
	let mut renderer = renderer(&asked);

	renderer.set_image_limit(256 * 128 * 4);
	load(&mut renderer, 1);
	renderer.draw(&scene(1, 100.0, 1.0));
	load(&mut renderer, 2);

	for _ in 0..3 {
		let frame = renderer.draw(&scene(2, 100.0, 1.0));

		assert_eq!(frame.pixels[..4], [255, 0, 0, 255]);
	}

	assert!(!renderer.images.contains_key(&1));
	assert!(renderer.images.contains_key(&2));
	assert!(renderer.share_image(1, 3));
	assert_eq!(
		renderer.draw(&scene(3, 100.0, 1.0)).pixels[..4],
		[255, 0, 0, 255]
	);
	assert!(Arc::ptr_eq(&renderer.images[&1], &renderer.images[&3]));

	// 最後の利用者がいなくなれば、ファイルも残さない。
	for id in 1..=3 {
		renderer.remove_image(id);
	}

	assert!(renderer.images.is_empty());
	assert!(renderer.pictures.files.is_empty());
	assert!(renderer.pictures.sources.is_empty());
	assert!(renderer.pictures.owners.is_empty());
}

/// メモリ警告では見えない写真を手放す。展開し直せない画像は、縮めも手放しもしない。
#[test]
fn trims_only_recoverable_pictures() {
	let asked = Rc::default();
	let mut renderer = renderer(&asked);

	load(&mut renderer, 1);
	assert!(renderer.set_image(2, 1024, 1, vec![255; 1024 * 4]));
	renderer.draw(&scene(2, 1.0, 1.0));
	renderer.trim();
	assert!(!renderer.images.contains_key(&1));
	assert_eq!(renderer.images[&2].width(), 1024);
	assert_eq!(
		renderer.draw(&scene(1, 100.0, 1.0)).pixels[..4],
		[255, 0, 0, 255]
	);
}

/// 展開に失敗した写真は、持っている画素を見せ続け、見えている間は読み直さない。
#[test]
fn keeps_pixels_when_decoding_fails() {
	let asked = Rc::new(RefCell::new(0));
	let count = asked.clone();
	let mut renderer = CpuRenderer::new();

	renderer.set_decoder(Rc::new(move |_, _| {
		*count.borrow_mut() += 1;
		None
	}));
	load(&mut renderer, 1);

	for _ in 0..3 {
		let frame = renderer.draw(&scene(1, 100.0, 20.0));

		assert_eq!(frame.pixels[..4], [255, 0, 0, 255]);
	}

	assert_eq!(*asked.borrow(), 1);
}
