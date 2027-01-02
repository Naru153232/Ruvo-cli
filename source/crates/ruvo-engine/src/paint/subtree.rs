//! 一部の要素を OS の表示やスクロール用に別の面に描く。

use ruvo_platform::{Color, Command, NodeId, Point, Rect, Scene, Size, Transform};

use super::{Frame, Painter};
use crate::scroll::{MAX_CONTENT_PIXELS, NativePage};

/// `id` の要素とその中身だけを、要素の左上を原点にして描く。OS の表示に渡す画像に使う。
///
/// 大きな要素は、画像が [`MAX_CONTENT_PIXELS`] に収まるように倍率を下げる。論理寸法は
/// 変えないので、呼び出し元は返った倍率を使えば元の大きさで表示できる。
pub fn paint_subtree(mut painter: Painter<'_>, id: NodeId) -> Option<Scene> {
	let rect = painter.tree.get(id)?.layout.rect;

	if rect.width <= 0.0 || rect.height <= 0.0 {
		return None;
	}

	painter.bounds = Rect::new(0.0, 0.0, rect.width, rect.height);
	painter.node(id, Point::default(), None);

	let mut scene = finish(painter, Color::TRANSPARENT);

	scene.scale = fit_scale(scene.size, scene.scale);
	Some(scene)
}

/// `size` を描く画素数が上限を超えない倍率を返す。超えなければ `scale` のまま。
///
/// 画素数の丸め方は描画側に合わせる。各辺は 1 画素以上で、16 ビットに収まる長さにする。
fn fit_scale(size: Size, scale: f32) -> f32 {
	let pixels =
		|scale: f32| (size.width * scale).round().max(1.0) * (size.height * scale).round().max(1.0);
	let mut fit = scale
		.min(f32::from(u16::MAX) / size.width.max(size.height))
		.min((MAX_CONTENT_PIXELS / (size.width * size.height)).sqrt());

	// 丸めで上限をわずかに超えることがあるので、収まるまで下げる。
	while pixels(fit) > MAX_CONTENT_PIXELS {
		fit *= 0.999;
	}

	fit
}

/// 通常の画面上の位置で描き、余白を含む範囲を別面の左上へ移す。
///
/// 先にスクロール位置から余白を引くと、倍率によっては端数が失われ、半画素の境界が変わる。
pub fn paint_page(mut painter: Painter<'_>, page: NativePage, margin: f32) -> Option<Scene> {
	let root = page.id;
	let rect = page.rect;
	let at = Point {
		x: rect.x,
		y: rect.y,
	};
	let bounds = Rect::new(
		rect.x,
		rect.y - margin,
		rect.width,
		rect.height + 2.0 * margin,
	);
	let shift = Transform::translate(-bounds.x, -bounds.y);

	painter.tree.get(root)?;
	painter.stacking.force_context(root);
	painter.bounds = bounds;
	painter.commands.push(Command::PushTransform(shift));
	painter.node(
		root,
		at,
		Some(Frame {
			root,
			at,
			rect: bounds,
		}),
	);
	painter.commands.push(Command::PopTransform);
	Some(finish(painter, page.background))
}

/// 上下の命令を1枚にまとめ、描いた範囲の大きさを返す。
fn finish(painter: Painter<'_>, background: Color) -> Scene {
	let (mut commands, top) = painter.layers.finish(painter.commands, &mut []);

	commands.extend(top);
	Scene {
		size: Size {
			width: painter.bounds.width,
			height: painter.bounds.height,
		},
		scale: painter.viewport.scale,
		background,
		commands,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 大きな要素だけ倍率を下げ、画素数を上限に収める。
	#[test]
	fn large_subtrees_fit_the_pixel_budget() {
		let small = Size {
			width: 300.0,
			height: 200.0,
		};
		let tall = Size {
			width: 390.0,
			height: 100_000.0,
		};
		let scale = fit_scale(tall, 3.0);

		assert_eq!(fit_scale(small, 3.0), 3.0);
		assert!(scale < 3.0);
		assert!((tall.width * scale).round() * (tall.height * scale).round() <= MAX_CONTENT_PIXELS);
	}
}
