//! UIツリーから描画命令を作る。

mod background;
mod blend;
mod border;
pub(crate) mod boxes;
mod canvas;
pub(crate) mod clip_path;
mod clipping;
mod contents;
mod control;
pub(crate) mod depth;
mod extent;
mod front;
mod geometry;
mod glass;
mod mask;
mod native;
mod overlay;
mod plane;
pub(crate) mod rows;
pub(crate) mod stacking;
mod subtree;
mod text;
mod text_clip;
mod visible;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use ruvo_platform::{
	Color, Command, Front, NodeId, Point, Rect, RoundedRect, Scene, Size, TextLayout, TextSystem,
	Transform, Viewport,
};

use crate::scroll::Bar;
use crate::selection::RunKey;
use crate::tree::{Node, Tree};
pub use control::Controls;
use stacking::Stacking;
pub use subtree::{paint_page, paint_subtree};
pub use text::{shown_range, shown_text, source_offset, text_origin};

/// 端より先へ引いた量に対する、中身の伸び。
const STRETCH: f32 = 0.3;

/// 描画命令を作る途中の状態。
pub struct Painter<'a> {
	pub tree: &'a Tree,
	pub stacking: Stacking<'a>,
	pub text: &'a mut dyn TextSystem,
	pub viewport: &'a Viewport,
	/// 描く面で見える範囲。CSS の長さや倍率の基準には元の viewport を使う。
	pub bounds: Rect,
	/// キャレットを見せるか。点滅の途中では消える。
	pub caret_visible: bool,
	/// 今見せるスクロールバー。
	pub bars: &'a [Bar],
	/// 表示した文字のうち、選ばれている範囲。
	pub selected: HashMap<RunKey, Range<usize>>,
	pub commands: Vec<Command>,
	/// 文中の要素の枠を描いている間だけ、囲む段落の配置と左上の位置。
	pub inline_text: Option<(Rc<dyn TextLayout>, Point)>,
	/// 普通の並びの中身を描いた後に、手前へ描く輪郭。要素とその枠を、描く順に積む。
	pub outlines: Vec<(NodeId, Rect)>,
	/// OS の表示を重ねる要素を集める。
	pub overlays: overlay::Stack,
	/// ホストが OS のガラスを表示できるか。
	pub native_glass: bool,
	/// OS のガラスにしている要素。この中のガラスは入れ子にせず、Ruvo が描く。
	pub glass: Option<NodeId>,
	/// 反応するガラスの中身をホストに渡す場合の描画命令。
	pub glass_children: Option<Vec<(NodeId, Scene)>>,
	/// 今の要素を含む、ガラスのまとまりと、つなげる距離。
	pub glass_container: Option<(NodeId, f32)>,
	/// OS のガラスより下と手前への、命令の振り分け。
	pub layers: glass::Layers,
	/// OS のガラスを使えないときに、近いガラスをつなげて描くまとまり。
	pub blend: Option<blend::Group>,
	/// 変形か効果を掛けている祖先の数。この中では、描く位置と画面の位置が一致しない。
	pub displaced: usize,
	/// OS の操作部品にした要素。
	pub controls: Controls,
	/// 動いている画面を手前の面に分けるか。
	pub separates: bool,
	/// 手前の面に分ける候補。最初に見つけた1つだけ。
	pub moving: Option<front::Candidate>,
	/// 手前の面の採否の理由と、対象の幅と高さ。計測に使う。
	pub front_note: Option<FrontNote>,
}

/// 手前の面の採否の理由と、対象の要素の幅と高さ。
pub type FrontNote = (&'static str, f32, f32);

/// 描いた結果。
pub struct Painted {
	pub scene: Scene,
	/// 描画面の上に重ねる表示。
	pub overlays: Vec<ruvo_platform::Overlay>,
	/// OS のガラスの手前に描く命令。ガラスがなければ空。
	pub top: Vec<Command>,
	/// それぞれのガラスに直接載せる命令。下の面にも手前の面にも含めない。
	pub glass_children: Option<Vec<(NodeId, Scene)>>,
	/// ほかのものに隠れて、OS の部品では見せられない要素。
	pub covered: BTreeSet<NodeId>,
	/// 動いている画面。`scene` と `top` には含めない。
	pub front: Option<Front>,
	/// 手前の面の採否の理由。
	pub front_note: Option<FrontNote>,
}

/// 中身を描いている要素。範囲を作る要素から、内側へ順に積む。
struct Step {
	id: NodeId,
	/// 切り抜きとスクロールが、描いている要素に及ぶか。
	holds: bool,
	/// 子の位置の原点。スクロールした分だけずれる。
	origin: Point,
	/// 切り抜く範囲。
	clip: Option<Rect>,
	/// 端より先へ引いて伸ばしているか。
	stretched: bool,
}

/// 切り抜きとスクロールを開き直すときの、始まりの要素とその位置と枠。
///
/// ふつうは描いている範囲自身。外側の切り抜きが中の一部にだけ及ぶ範囲では、外側の範囲になる。
#[derive(Clone, Copy)]
struct Frame {
	root: NodeId,
	at: Point,
	rect: Rect,
}

/// 固定された要素の、画面の左上からの位置を返す。
pub fn fixed_origin(tree: &Tree, id: NodeId) -> Point {
	// 配置では、親の中での位置として記録している。
	tree.path(id).fold(Point::default(), |point, id| {
		let rect = tree.nodes[&id].layout.rect;

		Point {
			x: point.x + rect.x,
			y: point.y + rect.y,
		}
	})
}

/// 画面全体の描画命令と、描画面の上に重ねる表示を作る。
pub fn paint(mut painter: Painter<'_>) -> Painted {
	let mut background = Color::WHITE;

	if let Some(root) = painter.tree.root {
		let node = &painter.tree.nodes[&root];

		// 透けた根の下は白く塗る。
		if node.style.paint.background.a >= 1.0 {
			background = node.style.paint.background;
		}

		painter.node(root, Point::default(), None);
	}

	let front = front::separate(&mut painter);

	let mut overlays = painter.overlays.finish();
	let covered = control::hide_covered(&painter.controls, &painter.commands, &mut overlays);
	let (commands, top) = painter.layers.finish(
		painter.commands,
		painter.glass_children.as_deref_mut().unwrap_or_default(),
	);
	let scene = Scene {
		size: Size {
			width: painter.viewport.width,
			height: painter.viewport.height,
		},
		scale: painter.viewport.scale,
		background,
		commands,
	};

	Painted {
		scene,
		overlays,
		top,
		glass_children: painter.glass_children,
		covered,
		front,
		front_note: painter.front_note,
	}
}

impl Painter<'_> {
	/// 四角形を1色で塗る。
	fn fill(&mut self, shape: RoundedRect, color: Color) {
		if !color.is_transparent() {
			let brush = ruvo_platform::Brush::Solid(color);

			self.commands.push(Command::Fill { shape, brush });
		}
	}

	/// 点を物理ピクセルに合わせる。
	fn snap_point(&self, point: Point) -> Point {
		Point {
			x: self.snap_value(point.x),
			y: self.snap_value(point.y),
		}
	}

	/// 変形しない箱は、元の両端から描画と切り抜きに使う枠を決める。
	/// 丸めた左上に寸法を足すと、隣の要素との間に 1 画素の隙間ができる。
	fn placed(&self, rect: Rect, transformed: bool) -> (Point, Rect) {
		let rect = if transformed { rect } else { self.snap(rect) };
		let at = Point {
			x: rect.x,
			y: rect.y,
		};

		(at, rect)
	}

	/// 各辺をこの画面の画素に合わせる。
	fn snap(&self, rect: Rect) -> Rect {
		snapped_rect(rect, self.viewport.scale)
	}

	/// 位置や長さを物理ピクセルの倍数に丸める。
	fn snap_value(&self, value: f32) -> f32 {
		snapped_value(value, self.viewport.scale)
	}
}

/// 負の半画素も正の側へ寄せる。整数画素ずつスクロールしても行の高さを変えない。
fn snapped_value(value: f32, scale: f32) -> f32 {
	let pixels = f64::from(value * scale);

	(pixels + 0.5).floor() as f32 / scale
}

/// 両端を元の座標から丸める。隣接する要素や、別の面に描く内容の境界を合わせる。
pub(crate) fn snapped_rect(rect: Rect, scale: f32) -> Rect {
	let (x, y) = (snapped_value(rect.x, scale), snapped_value(rect.y, scale));
	let right = snapped_value(rect.right(), scale);
	let bottom = snapped_value(rect.bottom(), scale);

	Rect::new(x, y, right - x, bottom - y)
}

/// 端より先へ引いたときの、伸びる変形を返す。動かした先の端を固定して広げる。
/// `rect` は、変形の前後の位置を表す座標での、要素の枠。
pub fn stretch(node: &Node, rect: Rect) -> Option<Transform> {
	let by = node.layout.stretch;

	if by == Point::default() {
		return None;
	}

	let view = rect.inset(node.style.layout.border_insets());

	let grow = |by: f32, size: f32| 1.0 + by.abs() * STRETCH / size.max(1.0);
	let anchor = |by: f32, start: f32, end: f32| if by > 0.0 { end } else { start };
	let (x, y) = (
		anchor(by.x, view.x, view.right()),
		anchor(by.y, view.y, view.bottom()),
	);
	let scale = Transform::scale(grow(by.x, view.width), grow(by.y, view.height));

	Some(
		Transform::translate(x, y)
			.then_inner(&scale)
			.then_inner(&Transform::translate(-x, -y)),
	)
}

/// 余白と枠線の内側を返す。
pub fn content_rect(node: &Node, rect: Rect) -> Rect {
	let [top, right, bottom, left] = node.layout.padding;

	rect.inset(node.style.layout.border_insets())
		.inset(ruvo_platform::Insets {
			top,
			right,
			bottom,
			left,
		})
}
