//! 画面の移り変わりのように、大きな要素がまるごと動いている間は、その命令を手前の面に分ける。
//!
//! ホストは手前の面を一度だけ描いて OS のレイヤーに置き、動きはレイヤーの位置と濃さで表す。
//! 分けても見た目が変わらないときだけ分ける。

use std::ops::Range;

use ruvo_platform::{Color, Command, Front, NodeId, Point, Rect, Scene, Size};

use super::Painter;
use super::extent::drawn;
use crate::css::style::Style;

/// 手前の面に分ける候補。
pub struct Candidate {
	/// この要素が作った命令の全体。変形と濃さの指定も含む。
	all: Range<usize>,
	/// そのうち、要素の中身の命令。
	inner: Range<usize>,
	offset: Point,
	opacity: f32,
	/// 描く前と後の、OS の表示の数。
	overlays: (usize, usize),
}

/// 命令を重ねる順に調べて、`at` で開いている切り抜きの範囲を返す。ほかの効果の中なら `None`。
fn open_clip(commands: &[Command], screen: Rect) -> Option<Rect> {
	let mut open: Vec<Option<Rect>> = Vec::new();

	for command in commands {
		match command {
			Command::PushClip(shape)
				if shape
					.radii
					.iter()
					.all(|r| r.width == 0.0 && r.height == 0.0) =>
			{
				open.push(Some(shape.rect));
			}
			Command::PushClip(_)
			| Command::PushOpacity(_)
			| Command::PushTransform(_)
			| Command::PushFilter(_)
			| Command::PushProjection { .. } => open.push(None),
			Command::PopClip
			| Command::PopOpacity
			| Command::PopTransform
			| Command::PopFilter
			| Command::PopProjection => {
				open.pop();
			}
			_ => {}
		}
	}

	(open.into_iter()).try_fold(screen, |shown, clip| Some(shown.intersect(&clip?)))
}

/// 下の画素を読む命令は、面を分けると結果が変わる。
fn reads_below(command: &Command) -> bool {
	matches!(
		command,
		Command::Backdrop { .. } | Command::PushFilter(_) | Command::PushProjection { .. }
	)
}

impl Painter<'_> {
	/// 画面に近い大きさの要素が、平行移動しているか濃さを変えている途中なら、候補にする。
	pub(super) fn moving_screen(
		&self,
		id: NodeId,
		style: &Style,
		size: Rect,
	) -> Option<(usize, usize, Point, f32)> {
		let large =
			size.width >= self.viewport.width * 0.9 && size.height >= self.viewport.height * 0.5;

		if !self.separates || self.moving.is_some() || self.displaced > 0 || !large {
			return None;
		}

		let offset = match style.paint.has_transform() {
			true => {
				let [a, b, c, d, x, y] = style.paint.flat_matrix(size.width, size.height)?.0;

				if [a, b, c, d] != [1.0, 0.0, 0.0, 1.0] {
					return None;
				}

				Point { x, y }
			}
			false => Point::default(),
		};
		let fading = style.paint.opacity < 1.0 && self.tree.moving.contains(&id);

		if (offset == Point::default() && !fading) || !style.paint.filter.is_empty() {
			return None;
		}

		let start = self.commands.len();

		Some((start, self.overlays.len(), offset, style.paint.opacity))
	}

	/// 要素を描き終えた範囲を覚える。
	pub(super) fn finish_moving(
		&mut self,
		(start, before, offset, opacity): (usize, usize, Point, f32),
		inner: Range<usize>,
	) {
		self.moving = Some(Candidate {
			all: start..self.commands.len(),
			inner,
			offset,
			opacity,
			overlays: (before, self.overlays.len()),
		});
	}
}

/// 候補を手前の面に分ける。後に描くものがあるか、OS の表示を含むときは分けない。
pub(super) fn separate(painter: &mut Painter<'_>) -> Option<Front> {
	let found = painter.moving.take()?;
	let (before, after) = found.overlays;
	let later = painter.commands[found.all.end..].iter();

	if before != after
		|| after != painter.overlays.len()
		|| later.clone().any(|command| drawn(command).is_some())
		|| painter.commands[found.inner.clone()]
			.iter()
			.any(reads_below)
	{
		return None;
	}

	let size = Size {
		width: painter.viewport.width,
		height: painter.viewport.height,
	};
	let screen = Rect::new(0.0, 0.0, size.width, size.height);
	let clip = open_clip(&painter.commands[..found.all.start], screen)?;
	let commands = painter.commands[found.inner].to_vec();

	painter.commands.drain(found.all);
	Some(Front {
		scene: Scene {
			size,
			scale: painter.viewport.scale,
			background: Color {
				r: 0.0,
				g: 0.0,
				b: 0.0,
				a: 0.0,
			},
			commands,
		},
		offset: found.offset,
		opacity: found.opacity,
		clip,
	})
}
