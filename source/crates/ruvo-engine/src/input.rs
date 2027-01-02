//! ポインター、キーの処理。クリック、長押し、スクロールの始まり、フォーカスを判断する。

mod context_menu;
mod control;
mod drag;
mod focus;
mod gesture;
mod hold;
mod hover;
mod keyboard;
mod press;
mod release;

pub use context_menu::ContextMenu;
pub use control::watch_control_drag;

use crate::css::style::Display;
use crate::engine::Engine;
use crate::hit::{local_point, screen_rect};
use crate::scroll::{Drag, Scrolling};
use crate::semantics::{has_role, is_operable, is_pressable};
use crate::text_input::Caret;
use crate::touch_edit::TouchEdit;
use crate::tree::{Node, Tree};
use gesture::Gesture;
use ruvo_platform::{
	Cursor, Event, JsEngine, KeyEvent, NodeId, Platform, Point, PointerButton, PointerEvent,
	PointerKind, PointerPhase, TextSelection, TextSystem, Time,
};
use serde_json::{Value, json};
use std::collections::HashMap;

/// 指がこれより動いたら、押す操作ではなくスクロールとみなす。
const TOUCH_SLOP: f32 = 8.0;
/// 長押しと判断するまでの時間。
const LONG_PRESS: Time = 500.0;
/// 自動スクロールの1回で進める時間の上限。描画が遅れても、大きく飛ばない。
const AUTO_SCROLL_STEP: Time = 64.0;
/// 連続した2回の押下をダブルクリックとみなす時間。
const DOUBLE_CLICK: Time = 400.0;

/// 入力の途中の状態。
#[derive(Default)]
pub struct Input {
	/// 押している点。
	presses: HashMap<u64, Press>,
	/// マウスの位置。画面が変わったときにホバーを調べ直す。
	pub mouse: Option<Point>,
	pub scrolling: Scrolling,
	/// 選択のドラッグで自動スクロールしている間の、前に進めた時刻。
	pub auto_scroll: Option<Time>,
	/// 最後のメニューを開く操作を、アプリが使ったか。
	menu_used: bool,
	/// 進行中の拡大と回転。
	gesture: Option<Gesture>,
	cursor: Cursor,
	last_click: Option<(NodeId, Time)>,
	/// 次の配置の後に、フォーカスした要素か編集中の OS の部品が見える位置へスクロールするか。
	pub reveal_focus: bool,
	/// 次の配置の後に、キャレットが見えるまで欄と祖先をスクロールするか。
	pub reveal_caret: bool,
	/// キーボードの入力を受けている、OS の操作部品の要素。
	pub typing_control: Option<NodeId>,
	/// 最後にキーボードの入力を受け終えた、OS の操作部品の要素。次の Tab は、ここから進む。
	pub left_control: Option<NodeId>,
	/// ホストに伝えた、表示した文字の選択範囲。
	pub reported_selection: Option<TextSelection>,
	/// 指で文字を選んでいる入力欄。
	pub touch_edit: Option<TouchEdit>,
	pub caret: Caret,
}

/// 押している1点。
struct Press {
	target: NodeId,
	start: Point,
	/// OS から中断の座標が届かない場合に備え、最後の入力を保存する。
	last: PointerEvent,
	last_time: Time,
	/// 離したときにクリックになるか。
	clicks: bool,
	/// 長押しと判断する時刻。
	long_press: Option<Time>,
	/// スクロールに切り替えた後の、動かす要素と向き。
	scrolls: Option<Drag>,
	velocity: Point,
	/// 動かすと広がる文字の選択。
	selecting: Option<Selecting>,
	/// 拡大と回転に使った指か。押す操作は既に取り消した。
	claimed: bool,
	/// アプリの要素が操作を受け持っているので、スクロールを始めない指か。
	held: bool,
}

/// 押したまま動かして広げる、文字の選択の種類。
#[derive(Clone, Copy)]
enum Selecting {
	/// 入力欄の中。
	Input(NodeId),
	/// 表示した文字。
	Text,
}

/// 選択のドラッグで動かす要素と速さ。
struct AutoScroll {
	target: NodeId,
	/// 1ミリ秒あたりのピクセル数。
	speed: Point,
	selecting: Selecting,
	/// 押している点の位置。
	point: Point,
}

impl Input {
	/// 要素を指す状態をすべて忘れる。ホストに伝えてあるカーソルと選択範囲、マウスの位置は残す。
	pub(crate) fn reset(&mut self) {
		let old = std::mem::take(self);

		self.mouse = old.mouse;
		self.cursor = old.cursor;
		self.reported_selection = old.reported_selection;
	}

	/// 次に処理が必要な時刻を返す。
	pub fn next_wake(&self) -> Option<Time> {
		let presses = self.presses.values().filter_map(|press| press.long_press);

		presses
			.chain(self.caret.next_blink())
			.chain(self.scrolling.next_wake())
			.reduce(f64::min)
	}

	/// 触れている指か、押しているボタンがあるかを返す。
	pub fn is_pressed(&self) -> bool {
		!self.presses.is_empty()
	}

	/// 一覧そのものを動かす指と、部品が操作を引き受けた指を区別する。
	pub(crate) fn holds_pointer(&self) -> bool {
		self.presses.values().any(|press| press.held)
	}

	/// キャレットを見せるかを返す。
	pub fn caret_visible(&self, now: Time) -> bool {
		self.caret.visible(now)
	}
}

/// ポインターのイベントをSDKの形にする。
fn pointer_payload(tree: &Tree, target: NodeId, event: &PointerEvent) -> Value {
	// 通知の処理中に消えた要素は、大きさを 0 として扱う。
	let (offset, width, height) = match tree.get(target) {
		Some(node) => {
			// 変形で潰れて逆にたどれないときは、変形前の位置から求める。
			let offset = local_point(tree, target, position(event)).unwrap_or_else(|| {
				let bounds = screen_rect(tree, target);

				Point {
					x: event.x - bounds.x,
					y: event.y - bounds.y,
				}
			});

			(offset, node.layout.rect.width, node.layout.rect.height)
		}
		None => (position(event), 0.0, 0.0),
	};

	json!({
		"pointerId": event.id,
		"pointerType": match event.kind {
			PointerKind::Mouse => "mouse",
			PointerKind::Touch => "touch",
			PointerKind::Pen => "pen",
		},
		"x": event.x,
		"y": event.y,
		"offsetX": offset.x,
		"offsetY": offset.y,
		"width": width,
		"height": height,
		"pressure": event.pen.pressure,
		"tiltX": event.pen.tilt_x,
		"tiltY": event.pen.tilt_y,
		"button": match event.button {
			PointerButton::Primary => 0,
			PointerButton::Middle => 1,
			PointerButton::Secondary => 2,
		},
	})
}

/// ポインターの最新位置を共通の論理座標として取り出す。
fn position(event: &PointerEvent) -> Point {
	Point {
		x: event.x,
		y: event.y,
	}
}

/// 位置だけのイベントを作る。
fn point_payload(point: Point) -> Value {
	json!({ "x": point.x, "y": point.y })
}

/// クリックできる要素を、自分から祖先の順に探す。
pub(crate) fn focus_target(tree: &Tree, id: NodeId) -> Option<NodeId> {
	tree.path(id).find(|id| is_focusable(tree, *id))
}

/// フォーカスを受け取れる要素かを返す。
fn is_focusable(tree: &Tree, id: NodeId) -> bool {
	let node = &tree.nodes[&id];
	let focusable = focusable(node).unwrap_or_else(|| has_role(node, is_operable));

	focusable && !node.is_disabled()
}

/// `focusable` の指定を返す。
fn focusable(node: &Node) -> Option<bool> {
	node.element()?.props.get("focusable")?.as_bool()
}

/// Enter と空白でクリックになる要素かを返す。フォーカスできると指定した要素も押せる。
fn is_key_pressable(node: &Node) -> bool {
	has_role(node, is_pressable) || focusable(node) == Some(true) && !node.is_text_field()
}

/// 使えない指定のある要素か、その中かを返す。
pub(crate) fn is_disabled(tree: &Tree, id: NodeId) -> bool {
	tree.path(id).any(|id| tree.nodes[&id].is_disabled())
}

/// 表示中で、配置の結果を持つ要素かを返す。
pub(crate) fn is_laid_out(tree: &Tree, id: NodeId) -> bool {
	tree.is_shown(id)
		&& (tree.path(id)).all(|id| tree.nodes[&id].style.layout.display != Display::None)
}

/// 入力の途中で対象を削除したり、親ごと隠したり、無効にしたり、根を替えた場合を除く。
pub(crate) fn input_available(tree: &Tree, id: NodeId) -> bool {
	tree.is_shown(id)
		&& tree.get(id).is_some_and(|node| !node.style.text.hidden)
		&& tree.path(id).all(|ancestor| {
			let node = &tree.nodes[&ancestor];

			!node.is_disabled() && node.style.layout.display != Display::None
		})
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// OS の戻る操作をキーボードと同じ経路へ渡す。押下を処理したかどうかを返す。
	pub fn go_back(&mut self) -> bool {
		let event = |down| {
			Event::Key(KeyEvent {
				down,
				key: "GoBack".into(),
				code: "BrowserBack".into(),
				repeat: false,
				modifiers: Default::default(),
			})
		};
		let handled = self.handle(event(true));

		self.handle(event(false));
		handled
	}

	/// OS の戻る操作を始められる画面を返す。非表示、無効、切り離された画面は対象外。
	pub fn back_target(&self) -> Option<NodeId> {
		(self.tree.back_targets.iter().rev().copied()).find(|id| input_available(&self.tree, *id))
	}

	/// OS の端のスワイプで戻れる画面を返す。SDK が指の動きを受ける画面は対象外。
	pub fn swipe_target(&self) -> Option<NodeId> {
		self.back_target()
			.filter(|id| !self.tree.drag_backs.contains(id))
	}

	/// ポインターのイベントを処理し、要素の上なら `true` を返す。
	pub(crate) fn pointer(&mut self, event: PointerEvent) -> bool {
		let point = position(&event);

		if event.kind == PointerKind::Mouse {
			self.input.mouse = (event.phase != PointerPhase::Leave).then_some(point);
			self.update_hover();
		}

		match event.phase {
			PointerPhase::Down => self.pointer_down(event, point, false),
			PointerPhase::Move => self.pointer_move(event, point),
			PointerPhase::Up => self.pointer_up(event, point),
			PointerPhase::Cancel => self.pointer_cancel(event),
			PointerPhase::Leave => true,
		}
	}
}
