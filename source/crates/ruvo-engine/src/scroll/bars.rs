//! スクロールバー。動かしている間だけ中身に重ねて示し、しばらくすると消す。

use ruvo_platform::{
	Brush, Color, Command, JsEngine, NodeId, Platform, Point, Rect, RoundedRect, TextSystem, Time,
};

use super::options;
use crate::css::style::Overflow;
use crate::engine::Engine;
use crate::hit::scroll_range;
use crate::paint::Painter;
use crate::tree::Node;

/// 動きが止まってから、消え始めるまでの時間。
const SHOWN: Time = 800.0;
/// 消え始める時刻の刻み。動かしている間に、時刻の依頼を何度も出し直さないようにする。
const STEP: Time = 100.0;
/// 消え始めてから、見えなくなるまでの時間。
const FADE: Time = 250.0;
/// つまみの太さ。
const THICKNESS: f32 = 4.0;
/// 枠との間隔。
const MARGIN: f32 = 2.0;
/// つまみの最小の長さ。
const SHORTEST: f32 = 32.0;
/// 端より先へ引いて縮んだときの、つまみの最小の長さ。
const SQUEEZED: f32 = 8.0;
/// つまみの色。明るい背景でも暗い背景でも見える灰色にする。
const COLOR: Color = Color::rgba(0.5, 0.5, 0.5, 0.7);
/// 高コントラストの設定での不透明度。
const HIGH_CONTRAST: f32 = 1.0;

/// 表示しているスクロールバー。
pub struct Bar {
	target: NodeId,
	/// 消え始める時刻。
	fades: Time,
	fading: bool,
	/// 今の濃さ。
	alpha: f32,
}

impl Bar {
	/// バーを出している要素を返す。
	pub fn target(&self) -> NodeId {
		self.target
	}

	/// 消えている途中かを返す。
	pub(super) fn is_fading(&self) -> bool {
		self.fading
	}

	/// 消え始める時刻を返す。既に消え始めていれば `None`。
	pub(super) fn fade_time(&self) -> Option<Time> {
		(!self.fading).then_some(self.fades)
	}
}

/// つまみの位置と長さを返す。`over` は端より先へ引いた長さ。
fn thumb(track: f32, view: f32, range: f32, scroll: f32, over: f32) -> (f32, f32) {
	let full = (track * view / (view + range)).max(SHORTEST);
	let size = (full - over.abs()).max(SQUEEZED).min(track);

	((track - size) * (scroll / range).clamp(0.0, 1.0), size)
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// スクロールバーを出し、消えるまでの時間を数え直す。
	pub(crate) fn show_bar(&mut self, id: NodeId) {
		// ホストに任せた要素には、ホストのスクロールバーが出る。
		if !self.platform.scroll_style().bars || self.native == Some(id) {
			return;
		}

		let bar = Bar {
			target: id,
			fades: ((self.platform.now() + SHOWN) / STEP).ceil() * STEP,
			fading: false,
			alpha: 1.0,
		};
		let bars = &mut self.input.scrolling.bars;

		match bars.iter_mut().find(|bar| bar.target == id) {
			Some(old) => *old = bar,
			None => bars.push(bar),
		}
	}

	/// 時刻になったスクロールバーを消し始める。
	pub(crate) fn wake_bars(&mut self, now: Time) {
		for bar in &mut self.input.scrolling.bars {
			bar.fading |= bar.fades <= now;
		}
	}

	/// 消えている途中のスクロールバーを薄くし、見えなくなったら捨てる。
	pub(super) fn fade_bars(&mut self, now: Time) {
		let tree = &self.tree;

		self.input.scrolling.bars.retain_mut(|bar| {
			if bar.fading {
				bar.alpha = 1.0 - ((now - bar.fades) / FADE).clamp(0.0, 1.0) as f32;
			}

			bar.alpha > 0.0 && tree.get(bar.target).is_some()
		});
	}
}

impl Painter<'_> {
	/// 要素のスクロールバーを、枠線の内側の `inner` に重ねて描く。
	pub fn scrollbars(&mut self, id: NodeId, node: &Node, inner: Rect) {
		let shown = self.bars.iter().find(|bar| bar.target == id);
		let alpha = match options::persistent_bar(self.tree, id) {
			true => 1.0,
			false => match shown {
				Some(bar) => bar.alpha,
				None => return,
			},
		};
		let (show_across, show_down) = options::indicators(self.tree, id);
		let limits = scroll_range(self.tree, id, self.viewport);
		let range = limits.size();
		let (layout, style) = (&node.layout, &node.style.layout);
		let is_root = node.parent.is_none();
		// 根では、キーボードに隠れた部分につまみを置かない。
		let hidden = match is_root {
			true => (self.viewport.keyboard_height - style.border[2]).max(0.0),
			false => 0.0,
		};
		let view = Point {
			x: inner.width,
			y: (inner.height - hidden).max(0.0),
		};
		// 見せる範囲の左上から数えた位置。
		let scrolled = Point {
			x: layout.scroll.x - limits.min.x,
			y: layout.scroll.y - limits.min.y,
		};
		let over = Point {
			x: layout.shift.x + layout.stretch.x,
			y: layout.shift.y + layout.stretch.y,
		};
		let shows = |overflow: Overflow, range: f32| overflow == Overflow::Scroll && range > 0.0;
		let (across, down) = (
			show_across && shows(style.overflow_x, range.x),
			show_down && shows(style.overflow_y, range.y),
		);
		let color = match options::indicator_style(self.tree, id) {
			Some("black") => Color::rgba(0.0, 0.0, 0.0, 0.5),
			Some("white") => Color::rgba(1.0, 1.0, 1.0, 0.6),
			_ => node.style.text.scrollbar_color.unwrap_or(COLOR),
		};
		// 縦横の両方があれば、角で重ならないように短くする。
		let corner = match across && down {
			true => THICKNESS + MARGIN,
			false => 0.0,
		};

		if down {
			let track = view.y - MARGIN * 2.0 - corner;
			let (at, size) = thumb(track, view.y, range.y, scrolled.y, over.y);
			let x = inner.right() - MARGIN - THICKNESS;

			self.thumb(
				Rect::new(x, inner.y + MARGIN + at, THICKNESS, size),
				color,
				alpha,
			);
		}

		if across {
			let track = view.x - MARGIN * 2.0 - corner;
			let (at, size) = thumb(track, view.x, range.x, scrolled.x, over.x);
			let y = inner.y + view.y - MARGIN - THICKNESS;

			self.thumb(
				Rect::new(inner.x + MARGIN + at, y, size, THICKNESS),
				color,
				alpha,
			);
		}
	}

	/// つまみを描く。
	fn thumb(&mut self, rect: Rect, mut color: Color, alpha: f32) {
		if rect.width <= 0.0 || rect.height <= 0.0 {
			return;
		}

		if self.viewport.high_contrast {
			color.a = HIGH_CONTRAST;
		}

		color.a *= alpha;
		self.commands.push(Command::Fill {
			shape: RoundedRect::even(rect, THICKNESS / 2.0),
			brush: Brush::Solid(color),
		});
	}
}
