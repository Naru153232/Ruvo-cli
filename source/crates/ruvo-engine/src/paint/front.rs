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

impl Candidate {
	/// 命令を `at` に `added` 個入れたときに、覚えた範囲を直す。
	pub(super) fn shift(&mut self, at: usize, added: usize) {
		if at >= self.all.end {
			return;
		}

		// 外枠の直前なら全体をずらす。変形や濃さの指定の内側なら、空だった中身も
		// 後から入れたガラスの装飾を含む。特に先頭の Backdrop を読み飛ばさない。
		if at <= self.all.start {
			self.all.start += added;
		}

		self.all.end += added;

		if at < self.inner.start {
			self.inner.start += added;
		}

		if at <= self.inner.end {
			self.inner.end += added;
		}
	}

	/// 外枠と中身が正しい順に収まり、まだ振り分けていない部分だけを取り出せるか調べる。
	fn can_separate(&self, painter: &Painter<'_>) -> bool {
		painter.layers.unrouted_from(self.all.start)
			&& self.all.start <= self.inner.start
			&& self.inner.start <= self.inner.end
			&& self.inner.end <= self.all.end
			&& self.all.end <= painter.commands.len()
			&& self.overlays.0 <= self.overlays.1
			&& self.overlays.1 == painter.overlays.len()
	}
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
			| Command::PushClipPath { .. }
			| Command::PushMask(_)
			| Command::PushOpacity(_)
			| Command::PushTransform(_)
			| Command::PushFilter(_)
			| Command::PushProjection { .. } => open.push(None),
			Command::PopClip
			| Command::PopOpacity
			| Command::PopTransform
			| Command::PopFilter
			| Command::PopMask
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
	/// 画面の半分以上の幅で変形した要素は、採否の理由を計測用に残す。
	pub(super) fn moving_screen(
		&mut self,
		id: NodeId,
		style: &Style,
		size: Rect,
	) -> Option<(usize, usize, Point, f32)> {
		let found = self.moving_candidate(id, style, size);
		let chosen = matches!(self.front_note, Some(("candidate", ..)));

		if !chosen && style.paint.has_transform() && size.width >= self.viewport.width * 0.5 {
			let reason = found.err().unwrap_or("candidate");

			self.front_note = Some((reason, size.width, size.height));
		}

		found.ok()
	}

	/// 手前の面の候補なら描き始めの状態を返し、違えば理由を返す。
	fn moving_candidate(
		&self,
		id: NodeId,
		style: &Style,
		size: Rect,
	) -> Result<(usize, usize, Point, f32), &'static str> {
		let large =
			size.width >= self.viewport.width * 0.9 && size.height >= self.viewport.height * 0.5;

		if !self.separates {
			return Err("host-cannot-separate");
		}

		if self.moving.is_some() {
			return Err("another-candidate");
		}

		if self.displaced > 0 {
			return Err("inside-transform-or-filter");
		}

		if !large {
			return Err("too-small");
		}

		let offset = match style.paint.has_transform() {
			true => {
				let Some(matrix) = style.paint.flat_matrix(size.width, size.height) else {
					return Err("3d-transform");
				};
				let [a, b, c, d, x, y] = matrix.0;

				if [a, b, c, d] != [1.0, 0.0, 0.0, 1.0] {
					return Err("not-translate-only");
				}

				Point { x, y }
			}
			false => Point::default(),
		};
		let fading = style.paint.opacity < 1.0 && self.tree.is_in_motion(id);

		// 移動が 0 でも分ける。指で戻し始めた直後も、OS のタブバーより手前に保つ。
		if !style.paint.has_transform() && !fading {
			return Err("not-moving");
		}

		if !style.paint.filter.is_empty() {
			return Err("filter");
		}

		// 切り抜きとマスクは OS のレイヤーで表せない。
		if style.paint.clip_path.is_some() || style.paint.mask.is_some() {
			return Err("clip-path-or-mask");
		}

		let start = self.commands.len();

		Ok((start, self.overlays.len(), offset, style.paint.opacity))
	}

	/// 候補にした要素の大きさを残したまま、採否の理由を書き換える。
	fn note_front(&mut self, reason: &'static str) {
		if let Some(note) = &mut self.front_note {
			note.0 = reason;
		}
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

/// 候補を手前の面に分ける。後に描くものがあるか、OS のガラスを含むときは分けない。
/// 中のほかの OS の表示には、手前の面より上に重ねる印を付ける。
pub(super) fn separate(painter: &mut Painter<'_>) -> Option<Front> {
	let found = painter.moving.take()?;
	let rejected = if !found.can_separate(painter) {
		Some("not-separable")
	} else if painter.commands[found.all.end..]
		.iter()
		.any(|command| drawn(command).is_some())
	{
		Some("drawn-after")
	} else if painter.commands[found.inner.clone()]
		.iter()
		.any(reads_below)
	{
		Some("reads-below")
	} else {
		None
	};

	if let Some(reason) = rejected {
		painter.note_front(reason);
		return None;
	}

	let size = Size {
		width: painter.viewport.width,
		height: painter.viewport.height,
	};
	let screen = Rect::new(0.0, 0.0, size.width, size.height);
	let Some(clip) = open_clip(&painter.commands[..found.all.start], screen) else {
		painter.note_front("inside-effect-or-round-clip");
		return None;
	};

	if !painter.overlays.lift(found.overlays.0) {
		painter.note_front("native-overlay");
		return None;
	}

	painter.note_front("separated");

	// 外枠は OS のレイヤーで表す。中身の文字やパスは複製せずに移す。
	let skip = found.inner.start - found.all.start;
	let commands = painter
		.commands
		.drain(found.all)
		.skip(skip)
		.take(found.inner.len())
		.collect();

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
