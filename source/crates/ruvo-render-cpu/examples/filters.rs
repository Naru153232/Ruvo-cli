//! `filter` と `backdrop-filter` の描画結果を、決まった位置の画素で確かめる。
//!
//! 使い方: `cargo run -p ruvo-render-cpu --example filters`
//! 合わない画素があれば、内容を表示して失敗で終わる。

use ruvo_platform::{Brush, Color, Command, Filter, Rect, RoundedRect, Scene, Size};
use ruvo_render_cpu::CpuRenderer;

/// 白。
const WHITE: Color = Color {
	r: 1.0,
	g: 1.0,
	b: 1.0,
	a: 1.0,
};

/// 黒。
const BLACK: Color = Color {
	r: 0.0,
	g: 0.0,
	b: 0.0,
	a: 1.0,
};

/// 角の丸くない四角形を作る。
fn square(x: f32, y: f32, width: f32, height: f32) -> RoundedRect {
	Rect::new(x, y, width, height).into()
}

/// 単色で塗る命令を作る。
fn fill(shape: RoundedRect, color: Color) -> Command {
	Command::Fill {
		shape,
		brush: Brush::Solid(color),
	}
}

/// 100x100 の白い画面に命令を描き、RGBA8 の画素を返す。
fn draw(commands: Vec<Command>) -> Vec<u8> {
	let scene = Scene {
		size: Size {
			width: 100.0,
			height: 100.0,
		},
		scale: 1.0,
		background: WHITE,
		commands,
	};
	let mut renderer = CpuRenderer::new();

	renderer.draw(&scene).pixels.to_vec()
}

/// 1画素の RGBA を返す。
fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
	let at = (y * 100 + x) * 4;

	[pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
}

/// 条件を満たさなければ、理由を表示して失敗で終わる。
fn expect(name: &str, ok: bool, value: [u8; 4]) {
	if !ok {
		eprintln!("{name}: 想定と違う画素 {value:?}");
		std::process::exit(1);
	}

	println!("{name}: {value:?}");
}

/// それぞれの効果を描いて、代表の画素を確かめる。
fn main() {
	// ぼかし: 黒い四角の縁の外側が灰色になる。
	let blurred = draw(vec![
		Command::PushFilter(vec![Filter::Blur(4.0)]),
		fill(square(30.0, 30.0, 40.0, 40.0), BLACK),
		Command::PopFilter,
	]);
	let edge = pixel(&blurred, 27, 50);

	expect("ぼかしの縁", edge[0] > 40 && edge[0] < 250, edge);

	// 影: 右下へずらした影が、四角の外に出る。
	let shadowed = draw(vec![
		Command::PushFilter(vec![Filter::DropShadow {
			x: 10.0,
			y: 10.0,
			blur: 0.0,
			color: BLACK,
		}]),
		fill(square(20.0, 20.0, 40.0, 40.0), WHITE),
		Command::PopFilter,
	]);
	let cast = pixel(&shadowed, 65, 65);

	expect("影", cast[0] < 30, cast);

	// 色の行列: 赤と青を入れ替える。
	let mut swap = [0.0; 20];

	swap[2] = 1.0;
	swap[6] = 1.0;
	swap[10] = 1.0;
	swap[18] = 1.0;

	let red = Color {
		r: 1.0,
		g: 0.0,
		b: 0.0,
		a: 1.0,
	};
	let recolored = draw(vec![
		Command::PushFilter(vec![Filter::Matrix(swap)]),
		fill(square(20.0, 20.0, 40.0, 40.0), red),
		Command::PopFilter,
	]);
	let blue = pixel(&recolored, 40, 40);

	expect("色の行列", blue[0] < 10 && blue[2] > 245, blue);

	// 背後のぼかし: 縞の上の四角の中だけが混ざる。
	let mut stripes: Vec<Command> = (0..10)
		.map(|index| fill(square(index as f32 * 10.0, 0.0, 5.0, 100.0), BLACK))
		.collect();

	stripes.push(Command::Backdrop {
		outline: None,
		shape: square(20.0, 20.0, 60.0, 60.0),
		filters: vec![Filter::Blur(6.0)],
	});

	let frosted = draw(stripes);
	let inside = pixel(&frosted, 52, 50);
	let outside = pixel(&frosted, 52, 5);

	expect(
		"背後のぼかし（中）",
		inside[0] > 60 && inside[0] < 200,
		inside,
	);
	expect("背後のぼかし（外）", outside[0] < 10, outside);
	println!("効果の画素を確認しました。");
}
