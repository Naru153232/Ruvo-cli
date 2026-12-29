//! 要素ごとの、触れる操作の受け取り方。`pointerEvents`、`hitSlop`、`pressRetentionOffset`、
//! `delayLongPress` の属性を読む。値の意味は React Native に合わせる。

use ruvo_platform::{NodeId, Point, Rect, Time};
use serde_json::Value;

use crate::tree::{Node, Tree};

/// 触れる操作の届き方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PointerEvents {
	#[default]
	Auto,
	/// 自分も中も受け取らず、後ろの要素へ通す。
	None,
	/// 自分だけ受け取らない。
	BoxNone,
	/// 中の要素だけ受け取らない。
	BoxOnly,
}

/// 指定のある要素だけが持つ値。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Touch {
	pub events: PointerEvents,
	/// 触れられる範囲を外側へ広げる幅。上、右、下、左の順。
	pub slop: [f32; 4],
	/// 押したままずれてもよい、外側の幅。
	pub retention: Option<[f32; 4]>,
	pub long_press: Option<Time>,
}

/// `上 右 下 左` の文字列を読む。数でない値があれば `None`。
fn edges(value: &Value) -> Option<[f32; 4]> {
	let mut sides = [0.0; 4];
	let mut parts = value.as_str()?.split_whitespace();

	for side in &mut sides {
		*side = parts.next()?.parse().ok().filter(|v: &f32| v.is_finite())?;
	}

	Some(sides)
}

impl Touch {
	/// 属性を反映する。関係のない名前なら `false` を返す。
	pub fn set(&mut self, name: &str, value: &Value) -> bool {
		match name {
			"pointerEvents" => {
				self.events = match value.as_str() {
					Some("none") => PointerEvents::None,
					Some("box-none") => PointerEvents::BoxNone,
					Some("box-only") => PointerEvents::BoxOnly,
					_ => PointerEvents::Auto,
				};
			}
			"hitSlop" => self.slop = edges(value).unwrap_or_default(),
			"pressRetentionOffset" => self.retention = edges(value),
			"delayLongPress" => {
				self.long_press = value.as_f64().filter(|v| v.is_finite()).map(|v| v.max(0.0));
			}
			_ => return false,
		}

		true
	}
}

impl Node {
	/// 触れる操作の届き方を返す。
	pub fn pointer_events(&self) -> PointerEvents {
		self.touch()
			.map_or_else(Default::default, |touch| touch.events)
	}

	/// 触れる操作の指定を返す。
	pub fn touch(&self) -> Option<&Touch> {
		self.element()?.touch.as_deref()
	}

	/// 要素の左上からの位置が、`sides` だけ広げた枠の中かを返す。
	pub fn is_within(&self, sides: [f32; 4], point: Point) -> bool {
		let [top, right, bottom, left] = sides;
		let rect = self.layout.rect;
		let area = Rect::new(
			-left,
			-top,
			rect.width + left + right,
			rect.height + top + bottom,
		);

		area.contains(point)
	}
}

impl Tree {
	/// 自分か祖先の指定で、中の要素が操作を受け取れないかを返す。
	pub fn blocks_inside(&self, id: NodeId) -> bool {
		let blocks = |events| matches!(events, PointerEvents::None | PointerEvents::BoxOnly);

		self.limits_touch
			&& (self.path(id)).any(|ancestor| blocks(self.nodes[&ancestor].pointer_events()))
	}

	/// `id` の属性が同じ、表示中の要素を返す。
	pub fn find_id(&self, name: &str) -> Option<NodeId> {
		let mut stack: Vec<NodeId> = self.root.into_iter().collect();

		while let Some(id) = stack.pop() {
			let node = &self.nodes[&id];

			if node.element().and_then(|element| element.text("id")) == Some(name) {
				return Some(id);
			}

			stack.extend(node.children.iter().rev());
		}

		None
	}

	/// 長押しと判断するまでの時間を、自分から祖先の順に探す。
	pub fn long_press_delay(&self, id: NodeId) -> Option<Time> {
		self.path(id)
			.find_map(|id| self.nodes[&id].touch()?.long_press)
	}
}
