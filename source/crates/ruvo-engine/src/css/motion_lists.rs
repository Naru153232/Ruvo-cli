//! `transition-*` と `animation-*` の、プロパティごとの一覧。
//!
//! 一覧の長さは互いに違ってよい。すべての宣言を反映した後に、名前の一覧の長さに合わせて組にする。

use std::rc::Rc;

use super::style::{AnimationSpec, Easing, Timing, Transition};

/// `ease` の曲線。
pub const EASE: Easing = Easing::Bezier(0.25, 0.1, 0.25, 1.0);

/// 1つの要素の、`transition-*` と `animation-*` の一覧。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MotionLists {
	pub transition: TransitionLists,
	pub animation: AnimationLists,
}

/// 時間と進み方の一覧。どれも空にはならない。
#[derive(Debug, Clone, PartialEq)]
pub struct TimingLists {
	pub duration: Vec<f32>,
	pub delay: Vec<f32>,
	pub easing: Vec<Easing>,
}

/// `transition-*` の一覧。
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionLists {
	/// `none` は空になる。
	pub property: Vec<Rc<str>>,
	pub timing: TimingLists,
}

/// `animation-*` の一覧。`name` 以外は空にはならない。
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationLists {
	/// `None` は、その組を動かさない。
	pub name: Vec<Option<Rc<str>>>,
	pub timing: TimingLists,
	pub iterations: Vec<f32>,
	/// 逆向きに始めるかと、向きを交互に変えるか。
	pub direction: Vec<(bool, bool)>,
	/// 始まる前と、終わった後の状態を保つか。
	pub fill: Vec<(bool, bool)>,
	pub paused: Vec<bool>,
}

/// 一覧の値を、足りなければ先頭から繰り返して返す。
fn cycled<T: Clone>(list: &[T], index: usize) -> T {
	list[index % list.len()].clone()
}

impl Default for TimingLists {
	/// CSSの初期値を返す。
	fn default() -> Self {
		Self {
			duration: vec![0.0],
			delay: vec![0.0],
			easing: vec![EASE],
		}
	}
}

impl Default for TransitionLists {
	/// CSSの初期値を返す。
	fn default() -> Self {
		Self {
			property: vec!["all".into()],
			timing: TimingLists::default(),
		}
	}
}

impl Default for AnimationLists {
	/// CSSの初期値を返す。
	fn default() -> Self {
		Self {
			name: vec![None],
			timing: TimingLists::default(),
			iterations: vec![1.0],
			direction: vec![(false, false)],
			fill: vec![(false, false)],
			paused: vec![false],
		}
	}
}

impl TimingLists {
	/// 同じ順番の値を組にする。
	fn at(&self, index: usize) -> Timing {
		Timing {
			duration: cycled(&self.duration, index),
			delay: cycled(&self.delay, index),
			easing: cycled(&self.easing, index),
		}
	}

	/// 組の一覧から、値ごとの一覧を作る。空なら初期値にする。
	fn split(timings: impl Iterator<Item = Timing>) -> Self {
		let mut lists = Self {
			duration: Vec::new(),
			delay: Vec::new(),
			easing: Vec::new(),
		};

		for timing in timings {
			lists.duration.push(timing.duration);
			lists.delay.push(timing.delay);
			lists.easing.push(timing.easing);
		}

		if lists.duration.is_empty() {
			lists = Self::default();
		}

		lists
	}
}

impl TransitionLists {
	/// 省略形で書かれた組を一覧にする。
	pub fn split(list: &[Transition]) -> Self {
		Self {
			property: list.iter().map(|item| item.property.clone()).collect(),
			timing: TimingLists::split(list.iter().map(|item| item.timing.clone())),
		}
	}

	/// 一覧を組にする。
	pub fn build(&self) -> Vec<Transition> {
		let build = |(index, property): (usize, &Rc<str>)| Transition {
			property: property.clone(),
			timing: self.timing.at(index),
		};

		self.property.iter().enumerate().map(build).collect()
	}
}

impl AnimationLists {
	/// 省略形で書かれた組を一覧にする。
	pub fn split(list: &[AnimationSpec]) -> Self {
		if list.is_empty() {
			return Self::default();
		}

		Self {
			name: list.iter().map(|item| Some(item.name.clone())).collect(),
			timing: TimingLists::split(list.iter().map(|item| item.timing.clone())),
			iterations: list.iter().map(|item| item.iterations).collect(),
			direction: (list.iter())
				.map(|item| (item.reverse, item.alternate))
				.collect(),
			fill: (list.iter())
				.map(|item| (item.fill_backwards, item.fill_forwards))
				.collect(),
			paused: list.iter().map(|item| item.paused).collect(),
		}
	}

	/// 一覧を組にする。
	pub fn build(&self) -> Vec<AnimationSpec> {
		let mut specs = Vec::new();

		for (index, name) in self.name.iter().enumerate() {
			let Some(name) = name else {
				continue;
			};
			let (reverse, alternate) = cycled(&self.direction, index);
			let (fill_backwards, fill_forwards) = cycled(&self.fill, index);

			specs.push(AnimationSpec {
				name: name.clone(),
				timing: self.timing.at(index),
				iterations: cycled(&self.iterations, index),
				reverse,
				alternate,
				fill_backwards,
				fill_forwards,
				paused: cycled(&self.paused, index),
			});
		}

		specs
	}
}
