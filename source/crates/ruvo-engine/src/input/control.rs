//! OS の操作部品の上から始めた指を、スクロールや引く操作に使う。
//!
//! 部品は描画面より手前で指を受けるので、そのままでは後ろの一覧が動かない。指が動き始めたら
//! ホストが [`Engine::control_yields`] で尋ね、使うなら部品の操作を取り消して
//! [`Engine::take_control_press`] から渡し始める。

use super::{TOUCH_SLOP, is_disabled};
use crate::engine::Engine;
use crate::hit::hit;
use ruvo_platform::{
	Control, ControlKind, JsEngine, NodeId, OverlayContent, Platform, Point, PointerEvent,
	TextSystem,
};

/// SDK の Router が、戻る操作を始められる端からの幅。router の EDGE と合わせる。
const BACK_EDGE: f32 = 24.0;

/// どの向きでも、部品の中で回すか、めくる操作になる種類か。
fn keeps_every_drag(kind: ControlKind) -> bool {
	matches!(
		kind,
		ControlKind::Wheel
			| ControlKind::Date
			| ControlKind::Time
			| ControlKind::DateTime
			| ControlKind::Days
	)
}

/// ホストが背後の操作のために、この部品の上で始まる指を監視する必要があるか。
///
/// 暦や輪は最初から OS に任せる。戻る操作を始められる左端だけは、指が動いてから
/// [`Engine::control_yields`] で決める。座標は画面の左端からの論理ピクセル。
pub fn watch_control_drag(kind: ControlKind, start_x: f32) -> bool {
	start_x <= BACK_EDGE || !keeps_every_drag(kind)
}

/// 部品が自分の操作に使う向きかを返す。`horizontal` は、指が主に横へ動いたか。
fn keeps_drag(control: &Control, horizontal: bool) -> bool {
	match control.kind {
		ControlKind::Slider => match control.variant.as_str() {
			"circular" => true,
			"vertical" => !horizontal,
			_ => horizontal,
		},
		// なぞって切り替えるか、文字を選ぶ。
		ControlKind::Switch
		| ControlKind::Segments
		| ControlKind::Rating
		| ControlKind::Combo
		| ControlKind::Search => horizontal,
		_ => keeps_every_drag(control.kind),
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// この位置にある OS の操作部品と、その外側の要素を返す。
	pub(super) fn behind_control(&self, point: Point) -> Option<(&Control, NodeId)> {
		let target = hit(&self.tree, point)?;

		self.tree.path(target).find_map(|id| {
			let overlay = self.overlays.iter().find(|overlay| overlay.node == id)?;
			let OverlayContent::Control(control) = &overlay.content else {
				return None;
			};

			Some((control, self.tree.get(id)?.parent?))
		})
	}

	/// OS の操作部品に `start` で触れて `now` まで動いた指を、後ろの操作に使うかを返す。
	///
	/// 部品が使わない向きで、後ろに動く一覧か、指を受け持てる要素があるときに使う。指が小さく
	/// 揺れただけなら `false` を返す。
	pub fn control_yields(&self, start: Point, now: Point) -> bool {
		let travel = Point {
			x: start.x - now.x,
			y: start.y - now.y,
		};
		let horizontal = travel.x.abs() > travel.y.abs();

		if travel.x.hypot(travel.y) <= TOUCH_SLOP {
			return false;
		}

		let Some((control, target)) = self.behind_control(start) else {
			return false;
		};

		// SDK が指で戻す画面では、左の端から内側へ引いた指を、部品より戻る操作に使う。
		let backs = horizontal
			&& travel.x < 0.0
			&& start.x <= BACK_EDGE
			&& (self.back_target()).is_some_and(|id| self.tree.drag_backs.contains(&id));

		if (!backs && keeps_drag(control, horizontal)) || is_disabled(&self.tree, target) {
			return false;
		}

		let responds = |id: NodeId| {
			(self.tree.nodes[&id].element()).is_some_and(|element| {
				[
					"onMoveShouldSetResponder",
					"onMoveShouldSetResponderCapture",
				]
				.iter()
				.any(|name| element.props.contains_key(name))
			})
		};

		self.scroll_start(target, travel).is_some() || self.tree.path(target).any(responds)
	}

	/// OS の操作部品から取り上げた指の、触れ始めを受け取る。部品とその中は押さない。
	///
	/// 続きの動きと離したことは、ほかの指と同じように [`Engine::handle`] へ渡す。
	pub fn take_control_press(&mut self, event: PointerEvent) {
		let point = Point {
			x: event.x,
			y: event.y,
		};

		self.pointer_down(event, point, true);
		self.settle();
	}
}
