//! 遷移とアニメーションのプロパティ。指定された一覧から各動きの値をまとめる。

use std::rc::Rc;

use crate::css::motion_lists::MotionLists;

/// 動きの指定。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Motion {
	pub transitions: Vec<Transition>,
	pub animations: Vec<AnimationSpec>,
	/// `!important` で決めたプロパティ。アニメーションでは変わらない。アニメーションがなければ空。
	pub important: Vec<Rc<str>>,
	/// プロパティごとに書かれた値。宣言をすべて反映した後に、上の2つにまとめる。
	lists: Option<Rc<MotionLists>>,
}

impl Motion {
	/// 書かれた一覧の写しを返す。なければCSSの初期値にする。
	pub(in crate::css) fn lists(&self) -> MotionLists {
		self.lists.as_deref().cloned().unwrap_or_default()
	}

	/// 書き換えられる一覧を返す。
	pub(in crate::css) fn lists_mut(&mut self) -> &mut MotionLists {
		Rc::make_mut(self.lists.get_or_insert_default())
	}

	/// 書かれた一覧を、動きごとの組にまとめる。
	pub(in crate::css) fn resolve(&mut self) {
		if let Some(lists) = &self.lists {
			self.transitions = lists.transition.build();
			self.animations = lists.animation.build();
		}
	}
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
	/// `all` はすべてのプロパティ。
	pub property: Rc<str>,
	pub timing: Timing,
}

/// 開始から終了までの時間と進み方。
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
	pub duration: f32,
	pub delay: f32,
	pub easing: Easing,
}

/// `steps()` で、値が跳ぶ場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jump {
	/// それぞれの段の始まり。
	Start,
	/// それぞれの段の終わり。
	End,
	/// 段の間だけ。始まりと終わりの値も1段ずつ見せる。
	None,
	/// 段の間と、始まりと終わりの両方。
	Both,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Easing {
	Linear,
	/// `linear()` の、入力の割合の順に並べた (入力, 出力) の点。
	Points(Rc<[(f32, f32)]>),
	/// 3次ベジエ曲線の2つの制御点。
	Bezier(f32, f32, f32, f32),
	/// 段数と、跳ぶ場所。
	Steps(u32, Jump),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimationSpec {
	pub name: Rc<str>,
	pub timing: Timing,
	/// `infinite` は無限大。
	pub iterations: f32,
	pub reverse: bool,
	pub alternate: bool,
	/// 始まる前に最初の状態を見せるか。
	pub fill_backwards: bool,
	/// 終わった後も最後の状態を保つか。
	pub fill_forwards: bool,
	pub paused: bool,
}
