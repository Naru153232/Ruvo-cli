//! 通常の画面、Web のスクロール面、CPU の再利用した画素を、ウィンドウを作らずに比べる。

use ruvo_platform::{Event, Viewport, WheelEvent};
use ruvo_protocol::{Module, Style, Update};

use super::App;

#[path = "scroll_tests/fractional.rs"]
mod fractional;

/// 緑と青の行を交互に並べる。枠の赤は行が描かれなかったときだけ見える。
fn list(scale: f32, extra: &str) -> App {
	rows(Viewport::new(400.0, 300.0, scale), extra, 100, 50.0)
}

/// 行数と高さを指定し、行の境界が物理画素の間に来る場合も同じ配色で調べる。
fn rows(viewport: Viewport, extra: &str, count: usize, height: f32) -> App {
	let mut app = App::new(viewport, Some(0.0)).unwrap();
	let code = format!(
		"const ops = [
		['create',1,'view'], ['root',1], ['create',2,'view'],
		['prop',2,'class','list'], ['insert',1,2,null]
	];
	for (let i=0; i<{count}; i++) {{
		ops.push(['create',i+3,'view'], ['prop',i+3,'class',i%2?'blue':'green'],
			['insert',2,i+3,null]);
	}}
	globalThis.__ruvo.commit(ops);"
	);
	let css = format!(
		".list{{height:300px;overflow:auto;background:red;{extra}}}
		.list>view{{height:{height}px;flex-shrink:0}}
		.green{{background:#00ff00}} .blue{{background:#0000ff}}"
	);

	app.output = None;
	app.engine.apply_update(Update {
		allow_http: false,
		reset_state: false,
		full_assets: false,
		rev: 1,
		entry: "src/App.tsx".into(),
		modules: vec![Module {
			id: "src/App.tsx".into(),
			code,
			map: None,
		}],
		styles: vec![Style {
			id: "src/App.css".into(),
			css,
		}],
		assets: Vec::new(),
		removed: Vec::new(),
	});
	app.engine.frame();
	app
}

/// 全体を描く場合と、別面にしてから余白を除いた場合を、枠内の各行の全画素で比べる。
fn check_native(app: &mut App, margin: f32) {
	let page = app.engine.native_page().unwrap();
	let scale = app.engine.last_frame().scale;
	let pixels = |value: f32| (value * scale).round() as usize;
	let expected = app.renderer.draw(app.engine.last_frame());
	let stride = expected.width as usize * 4;
	let expected = expected.pixels.to_owned();

	app.engine.set_native_scroll(Some(page.id));
	let scene = app.engine.native_scene(page, margin).unwrap();
	let actual = app.renderer.draw(&scene);
	let row = actual.width as usize * 4;

	assert_eq!(actual.width as usize, pixels(page.rect.width));
	assert_eq!(
		actual.height as usize,
		pixels(page.rect.height) + 2 * pixels(margin)
	);

	for y in 0..pixels(page.rect.height) {
		let source = (pixels(page.rect.y) + y) * stride + pixels(page.rect.x) * 4;
		let target = (pixels(margin) + y) * row;

		assert!(
			actual.pixels[target..target + row] == expected[source..source + row],
			"スクロール面の {y} 行目が異なる。枠 {page:?}、余白 {margin}"
		);
	}
}

/// 画面一杯の初期表示、左上から離れた枠、倍率、末尾を確かめる。
#[test]
fn native_page_matches_the_visible_part_of_the_screen() {
	for (scale, style) in [
		(1.0, ""),
		(1.5, ""),
		(2.0, "width:350px;height:240px;margin:20px"),
	] {
		let mut app = list(scale, style);

		check_native(&mut app, 150.0);
		app.engine.native_scroll_to(5000.0);
		app.engine.invalidate();
		app.engine.frame();
		let page = app.engine.native_page().unwrap();

		assert_eq!(page.top, page.height - page.rect.height);
		check_native(&mut app, 150.0);
	}
}

/// 別面だけを描き足しても、末尾や逆方向、端数のある位置で全体描画と同じ画素になる。
#[test]
fn native_refill_uses_the_current_clamped_position() {
	for scale in [1.0, 1.25, 2.0] {
		let mut app = rows(
			Viewport::new(128.0, 80.0, scale),
			"height:100%",
			160,
			17.375,
		);
		let mut page = app.engine.native_page().unwrap();

		app.engine.set_native_scroll(Some(page.id));

		for top in [103.5, 560.0, 3000.0, 721.25, -10.0] {
			app.engine.native_scroll_to(top);
			page = app.engine.native_refill(page).unwrap();
			let scene = app.engine.native_scene(page, page.margin).unwrap();

			app.engine.invalidate();
			assert!(app.engine.native_refill(page).is_none());
			app.engine.frame();
			assert_eq!(app.engine.native_page(), Some(page));
			let full = app.engine.native_scene(page, page.margin).unwrap();
			let expected = app.renderer.draw(&full).pixels.to_owned();

			assert!(app.renderer.draw(&scene).pixels == expected);
			check_native(&mut app, page.margin);
		}

		app.engine
			.handle(Event::Viewport(Viewport::new(142.0, 79.0, scale)));
		assert!(app.engine.native_refill(page).is_none());
		app.engine.set_native_scroll(None);
		assert!(app.engine.native_refill(page).is_none());
	}
}

/// 別面に置くと、見えない背景が現れたり、切り抜いた角を塗りつぶしたりする。
#[test]
fn hidden_and_rounded_pages_stay_in_the_regular_scene() {
	for style in ["visibility:hidden", "border-radius:30px"] {
		assert!(list(1.0, style).engine.native_page().is_none(), "{style}");
	}
}

/// 同じ位置へ移動する処理を2つの Engine に送る。
fn wheel(app: &mut App, delta_y: f32) {
	assert!(app.engine.handle(Event::Wheel(WheelEvent {
		x: 40.0,
		y: 40.0,
		delta_x: 0.0,
		delta_y,
	})));
}

/// 初回、描いた画素の再利用、余白を越えた再構築、末尾と逆方向の全画素を比較する。
#[test]
fn scroll_layer_matches_a_full_redraw() {
	for (scale, style) in [
		(1.0, ""),
		(1.5, ""),
		(2.0, "width:350px;height:240px;margin:20px"),
	] {
		let mut full = list(scale, style);
		let mut cached = list(scale, style);

		cached.draw().unwrap();

		for (step, delta) in [15.0, 15.0, 60.0, 250.0, 5000.0, -55.0]
			.into_iter()
			.enumerate()
		{
			wheel(&mut full, delta);
			wheel(&mut cached, delta);
			let expected = full.renderer.draw(full.engine.frame());

			let actual = cached.draw().unwrap();

			assert!(
				expected.pixels == actual.pixels,
				"段階 {step}、倍率 {scale} の画素が異なる"
			);
			// 倍率 1.5 の最後の移動は 82.5 画素なので、全体描画に戻す。
			let aligned = !(scale == 1.5 && step == 5);

			assert_eq!(
				cached.engine.scroll_layer().is_some(),
				step > 0 && aligned,
				"段階 {step}"
			);
		}
	}
}

/// 警告と背面への移動で、描き直せる命令をその場で手放す。再描画時には下地も更新する。
#[test]
fn memory_pressure_drops_cached_commands_and_repaints_at_the_current_position() {
	use ruvo_platform::Lifecycle;
	use std::rc::Rc;

	for event in [
		Event::MemoryWarning,
		Event::Lifecycle(Lifecycle::Background),
	] {
		let mut full = list(1.0, "");
		let mut cached = list(1.0, "");

		cached.draw().unwrap();

		for _ in 0..2 {
			wheel(&mut full, 30.0);
			wheel(&mut cached, 30.0);
			cached.draw().unwrap();
		}

		let content = Rc::downgrade(&cached.engine.scroll_layer().unwrap().content);

		cached.engine.handle(event);
		assert!(content.upgrade().is_none());
		cached.engine.handle(Event::Lifecycle(Lifecycle::Active));
		let expected = full.renderer.draw(full.engine.frame());

		assert!(cached.draw().unwrap().pixels == expected.pixels);
		assert!(cached.engine.scroll_layer().is_none());
	}
}

/// 高密度の表示では余白に確保する画素を抑え、余白の取れない大画面では別面を使わない。
#[test]
fn bounds_the_physical_size_of_the_extra_rows() {
	let mut app = list(3.0, "height:844px");

	app.engine
		.handle(Event::Viewport(Viewport::new(390.0, 844.0, 3.0)));
	app.engine.frame();
	let page = app.engine.native_page().unwrap();
	let extra = 2.0 * page.margin * 3.0 * 1170.0;

	assert!(page.margin > 0.0 && extra <= 1024.0 * 1024.0);
	app.engine
		.handle(Event::Viewport(Viewport::new(1200.0, 844.0, 3.0)));
	app.engine.frame();
	assert!(app.engine.native_page().is_none());
}
