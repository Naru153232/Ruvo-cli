//! 先に描いたものを読む回数と、背景への効果を重ねた結果を、画素で確かめる。

use ruvo_platform::{
	Brush, Color, Command, Filter, PathSegment, Point, Rect, RoundedRect, Scene, Size, Transform,
	VectorPath,
};
use vello_cpu::kurbo::Affine;

use crate::{Area, CpuRenderer, filters};

/// 指定した大きさの白い画面。
fn scene(width: f32, height: f32) -> Scene {
	Scene {
		size: Size { width, height },
		scale: 1.0,
		background: Color::WHITE,
		commands: Vec::new(),
	}
}

/// 1色で塗る命令を作る。
fn fill(shape: impl Into<RoundedRect>, color: Color) -> Command {
	Command::Fill {
		shape: shape.into(),
		brush: Brush::Solid(color),
	}
}

/// 背景をぼかす命令を作る。
fn blur(shape: impl Into<RoundedRect>, sigma: f32) -> Command {
	Command::Backdrop {
		shape: shape.into(),
		outline: None,
		filters: vec![Filter::Blur(sigma)],
	}
}

/// 同じ場所に何枚重ねても、中間描画の回数はぼかしの数だけ。
#[test]
fn overlapping_backdrops_are_read_once_each() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(10.0, 10.0);
	let shape = Rect::new(1.0, 1.0, 8.0, 8.0);

	scene.commands.push(fill(shape, Color::BLACK));

	for n in 1..=16 {
		scene.commands.push(blur(shape, 2.0));

		let pixels = renderer.draw(&scene).pixels;

		assert!(pixels[(5 * 10 + 5) * 4] > 0);
		assert_eq!(renderer.backdrops.len(), n);
	}
}

/// 間隔8pxの44px丸ボタンを4列2行に置く。ぼかしの参照範囲が重なっても各1回。
#[test]
fn adjacent_glass_buttons_share_the_background() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(200.0, 96.0);

	for i in 0..8 {
		let x = (i % 4) as f32 * 52.0;
		let y = (i / 4) as f32 * 52.0;
		let shape = RoundedRect::even(Rect::new(x, y, 44.0, 44.0), 22.0);

		scene.commands.push(blur(shape, 24.0));
		scene
			.commands
			.push(fill(shape, Color::rgba(1.0, 1.0, 1.0, 0.55)));
	}

	renderer.draw(&scene);

	let read: usize = renderer.backdrops.iter().map(Area::pixels).sum();

	assert_eq!(renderer.backdrops.len(), 8);
	// 各列の幅は丸めの余白1px、ぼかし72pxを含め、左右の端で切り取る。
	assert_eq!(read, (117 + 169 + 169 + 117) * 96 * 2);
}

/// 切り抜きに合わせた部分と、倍率を反映したぼかしの余白だけを読む。
#[test]
fn reads_only_the_clip_and_bleed_at_physical_scale() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(128.0, 128.0);
	let all = Rect::new(0.0, 0.0, 128.0, 128.0);

	scene.scale = 2.0;
	scene.commands = vec![
		Command::PushClip(Rect::new(30.0, 40.0, 6.0, 8.0).into()),
		blur(all, 2.0),
		Command::PopClip,
		blur(Rect::new(130.0, 5.0, 6.0, 8.0), 2.0),
		Command::Backdrop {
			shape: all.into(),
			filters: Vec::new(),
			outline: None,
		},
	];
	renderer.draw(&scene);
	assert_eq!(
		renderer.backdrops,
		[Area {
			left: 47,
			top: 67,
			right: 85,
			bottom: 109
		}]
	);
}

/// 後のぼかしの範囲で前の入力まで切らない。前の結果を画像にして渡した場合と一致する。
#[test]
fn shifted_backdrops_use_the_already_composited_pixels() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(32.0, 10.0);
	let all = Rect::new(0.0, 0.0, 32.0, 10.0);

	scene.commands = vec![
		fill(Rect::new(9.0, 0.0, 3.0, 10.0), Color::BLACK),
		blur(Rect::new(7.0, 0.0, 14.0, 10.0), 3.0),
	];

	let first = renderer.draw(&scene).pixels.to_vec();
	let second = blur(Rect::new(16.0, 0.0, 8.0, 10.0), 1.5);

	scene.commands.push(second.clone());

	let actual = renderer.draw(&scene).pixels.to_vec();

	assert!(renderer.set_image(1, 32, 10, first));
	scene.commands = vec![
		Command::Image {
			id: 1,
			rect: all,
			clip: all.into(),
		},
		second,
	];
	assert_eq!(actual, renderer.draw(&scene).pixels);
}

/// 半透明のまとまりは、背景の取得時にも最後の合成時にも不透明度を1回だけ掛ける。
#[test]
fn opacity_is_applied_to_each_snapshot_of_a_group() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(10.0, 10.0);
	let all = Rect::new(0.0, 0.0, 10.0, 10.0);
	let mut swap = [0.0; 20];

	// 赤と青を入れ替える。
	for i in [2, 6, 10, 18] {
		swap[i] = 1.0;
	}

	let effect = Command::Backdrop {
		shape: all.into(),
		filters: vec![Filter::Matrix(swap)],
		outline: None,
	};

	scene.commands = vec![
		Command::PushOpacity(0.5),
		fill(all, Color::rgba(1.0, 0.0, 0.0, 1.0)),
		effect.clone(),
		effect,
		Command::PopOpacity,
	];

	let pixels = renderer.draw(&scene).pixels;

	assert_eq!(pixels[0], 255);
	assert!((222..=224).contains(&pixels[1]));
	assert_eq!(pixels[1], pixels[2]);
	assert_eq!(renderer.backdrops.len(), 2);
}

/// 透明度1の面を開いて記録を使っても、輪郭、変形、切り抜き、別の面の効果を保つ。
#[test]
fn replay_keeps_clips_outlines_and_nested_effects() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(32.0, 20.0);
	let rect = Rect::new(0.0, 0.0, 24.0, 20.0);
	let outline = VectorPath(vec![
		PathSegment::Move(Point { x: 2.0, y: 2.0 }),
		PathSegment::Line(Point { x: 19.0, y: 2.0 }),
		PathSegment::Line(Point { x: 2.0, y: 17.0 }),
		PathSegment::Close,
	]);

	// 半透明の縁を直接白に重ねる場合と、透明な面を経て白に重ねる場合に
	// 丸めの差が出ないよう、面の内側の最初の命令で白く塗っておく。
	scene.commands = vec![
		fill(Rect::new(0.0, 0.0, 32.0, 20.0), Color::WHITE),
		Command::PushTransform(Transform::translate(3.0, 0.0)),
		Command::PushClip(RoundedRect::even(rect, 3.0)),
		Command::PushFilter(vec![Filter::Blur(1.0)]),
		fill(Rect::new(3.0, 2.0, 9.0, 14.0), Color::BLACK),
		blur(rect, 1.0),
		Command::PopFilter,
		Command::Backdrop {
			shape: rect.into(),
			filters: vec![Filter::Blur(2.0)],
			outline: Some(outline.into()),
		},
		blur(rect, 1.5),
		Command::PopClip,
		Command::PopTransform,
	];

	let direct = renderer.draw(&scene).pixels.to_vec();

	scene.commands.insert(0, Command::PushOpacity(1.0));
	scene.commands.push(Command::PopOpacity);
	assert_eq!(renderer.draw(&scene).pixels, direct);
	assert_eq!(renderer.backdrops.len(), 3);
}

/// 巨大なぼかしでも、重みの数と読み出す範囲には上限がある。
#[test]
fn oversized_blur_is_bounded() {
	let mut renderer = CpuRenderer::new();
	let mut scene = scene(1.0, 1.0);

	scene
		.commands
		.push(blur(Rect::new(0.0, 0.0, 1.0, 1.0), f32::MAX));
	assert_eq!(renderer.draw(&scene).pixels, [255; 4]);
	assert_eq!(renderer.backdrops, [Area::whole((1, 1))]);
}

/// 極端な変形や影のずれでも、画面外を読むときの計算は整数の範囲に収める。
#[test]
fn large_filter_offsets_stay_in_bounds() {
	let mut pixels = [32, 24, 12, 64];
	let shift = Filter::DropShadow {
		x: -f32::MAX,
		y: 0.0,
		blur: 12.0,
		color: Color::BLACK,
	};

	filters::apply(&mut pixels, 1, 1, &shift, Affine::IDENTITY);
	assert_eq!(pixels, [32, 24, 12, 64]);

	let shear = Affine::new([1.0, 0.0, 1e24, 1.0, 0.0, 0.0]);

	filters::apply(&mut pixels, 1, 1, &Filter::Blur(1.0), shear);
	assert_eq!(pixels, [32, 24, 12, 64]);
}
