//! 画素の境界に端数が生じる配置、スクロール位置、倍率を組み合わせる。

use ruvo_platform::{Event, Rect, Viewport};

use super::{check_native, rows, wheel};

/// 行の上下が半画素に来るとき、末尾から戻っても隣の行との間に赤い下地が見えない。
#[test]
fn fractional_rows_meet_with_and_without_a_cached_layer() {
	let page = || rows(Viewport::new(128.0, 80.0, 1.0), "height:100%", 160, 17.375);
	let mut full = page();
	let mut cached = page();
	let mut key = None;

	for delta in [0.0, 2700.0, -120.0, -8.0, -8.0] {
		if delta != 0.0 {
			wheel(&mut full, delta);
			wheel(&mut cached, delta);
		}

		let expected = full.renderer.draw(full.engine.frame());
		let actual = cached.draw().unwrap();

		assert!(
			!expected
				.pixels
				.as_chunks::<4>()
				.0
				.contains(&[255, 0, 0, 255])
		);
		assert!(actual.pixels == expected.pixels);

		if delta < 0.0 {
			let layer = cached.engine.scroll_layer().unwrap();

			assert_eq!(*key.get_or_insert(layer.key), layer.key);
		}
	}

	cached.engine.handle(Event::MemoryWarning);
	cached.renderer.trim();
	let expected = full.renderer.draw(full.engine.frame());

	assert!(cached.draw().unwrap().pixels == expected.pixels);
	assert!(cached.engine.scroll_layer().is_none());
}

/// 別面の上に余白を加えても、負の半画素で始まる行を同じ位置に描く。
#[test]
fn native_page_preserves_half_pixels_above_the_top_edge() {
	for (viewport, height, top) in [
		(Viewport::new(128.0, 80.0, 1.0), 17.375, 2304.0),
		(Viewport::new(128.0, 80.0, 1.0), 16.0, 2.5),
		(Viewport::new(124.0, 85.0, 1.25), 17.5, 2304.0),
	] {
		let mut app = rows(viewport, "height:100%", 160, height);
		let page = app.engine.native_page().unwrap();

		app.engine.set_native_scroll(Some(page.id));
		app.engine.native_scroll_to(top);
		app.engine.invalidate();
		app.engine.frame();
		check_native(&mut app, page.margin);
	}
}

/// 画面を縦横に回して倍率を変えた後も、通常描画と同じ両端を使って別面の幅と高さを求める。
#[test]
fn fractional_bounds_follow_resized_viewports() {
	let list = |v| rows(v, "margin:5px;height:82%;width:86%", 160, 16.0);
	let initial = Viewport::new(128.0, 80.0, 1.0);
	let mut full = list(initial);
	let mut cached = list(initial);

	for (w, h, scale) in [(120.0, 96.0, 1.25), (96.0, 120.0, 1.5), (120.0, 96.0, 3.0)] {
		let viewport = Viewport::new(w, h, scale);

		full.engine.handle(Event::Viewport(viewport));
		cached.engine.handle(Event::Viewport(viewport));
		full.engine.frame();
		cached.draw().unwrap();

		for delta in [8.0, 12.0, 12.0] {
			wheel(&mut full, delta);
			wheel(&mut cached, delta);
			let expected = full.renderer.draw(full.engine.frame());

			assert!(cached.draw().unwrap().pixels == expected.pixels);
		}

		assert!(cached.engine.scroll_layer().is_some());

		let mut native = list(viewport);
		let page = native.engine.native_page().unwrap();

		check_native(&mut native, page.margin);
	}
}

/// 左上が半画素なら、幅を単独で丸めた値と左右の差は 1 画素違う。
#[test]
fn native_page_rounds_both_edges_at_high_density() {
	let mut app = rows(
		Viewport::new(128.0, 80.0, 2.0),
		"margin:0.25px;width:120.25px;height:72.25px",
		160,
		16.0,
	);
	let page = app.engine.native_page().unwrap();

	assert_eq!(page.rect, Rect::new(0.5, 0.5, 120.0, 72.0));
	check_native(&mut app, page.margin);
}

/// 高さが奇数画素なら、余白を論理座標で正確に表せない倍率でも行をずらさない。
#[test]
fn cached_layer_handles_a_non_integral_margin() {
	let page = || rows(Viewport::new(83.0, 122.0, 1.5), "height:100%", 160, 17.5);
	let mut full = page();
	let mut cached = page();

	cached.draw().unwrap();

	for delta in [72.0, 12.0, 12.0] {
		wheel(&mut full, delta);
		wheel(&mut cached, delta);
		let expected = full.renderer.draw(full.engine.frame());

		assert!(cached.draw().unwrap().pixels == expected.pixels);
	}

	assert!(cached.engine.scroll_layer().is_some());
}
