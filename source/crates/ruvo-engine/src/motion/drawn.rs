//! 動きの途中の値を基準のスタイルに入れ、直前に作ったスタイルを使い回す。
//!
//! 主な機能
//! - 値が変わらないフレームで、同じスタイルをそのまま返す
//! - 2 つ前のフレームの領域への書き込みによる、毎フレームの複製の省略

use std::rc::Rc;

use ruvo_platform::Time;

use super::property::Value;
use super::{PROPERTIES, Style};

/// 動きを次に進める時期。後に書いたものほど早い。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Next {
	/// 止まっているか終わっていて、指定が変わるまで同じ見た目になる。
	Still,
	/// この時刻までは見た目が変わらない。
	At(Time),
	/// 次の画面更新で進める。
	Frame,
}

impl Next {
	/// 2 つの動きのうち、早い方の時期を返す。
	pub(super) fn sooner(self, other: Self) -> Self {
		match (self, other) {
			(Self::Frame, _) | (_, Self::Frame) => Self::Frame,
			(Self::At(a), Self::At(b)) => Self::At(a.min(b)),
			(Self::Still, next) | (next, Self::Still) => next,
		}
	}
}

/// [`PROPERTIES`] の番号と、今の値。同じ番号は 1 つだけ持つ。
#[derive(Default, PartialEq)]
pub(super) struct Values(Vec<(usize, Value)>);

impl Values {
	/// 後に適用する動きの値で置き換える。
	pub fn set(&mut self, index: usize, value: Value) {
		match self.0.iter_mut().find(|(at, _)| *at == index) {
			Some((_, slot)) => *slot = value,
			None => self.0.push((index, value)),
		}
	}

	/// 基準の値に重ねる。
	fn write(&self, style: &mut Style) {
		for (index, value) in &self.0 {
			(PROPERTIES[*index].set)(style, value.clone());
		}
	}

	/// 前に値を入れたスタイルへ、複製し直さずに書き込めるかを返す。
	fn overwrites(&self, other: &Self) -> bool {
		// `none` や `auto` は書き込まずに基準の値を見せる種類があり、前の値が残ってしまう。
		let fixed = |value: &Value| !matches!(value, Value::Length(None));

		self.0.len() == other.0.len()
			&& (self.0.iter().zip(&other.0)).all(|((a, value), (b, _))| a == b && fixed(value))
	}
}

/// 直前に見せた値とスタイル。続きのある間だけ持つ。
pub(super) struct Drawn {
	base: Rc<Style>,
	values: Values,
	shown: Rc<Style>,
	/// その前のフレームのスタイル。`values` と同じプロパティを、同じ順に入れてある。
	spare: Option<Rc<Style>>,
}

impl Drawn {
	/// `base` に `values` を入れたスタイルを返す。`keeps` は、次のフレームも進めるか。
	pub fn style(
		slot: &mut Option<Self>,
		base: &Rc<Style>,
		values: Values,
		keeps: bool,
	) -> Rc<Style> {
		let previous = slot.take().filter(|drawn| Rc::ptr_eq(&drawn.base, base));

		if values.0.is_empty() {
			return base.clone();
		}

		if let Some(drawn) = &previous
			&& drawn.values == values
		{
			let shown = drawn.shown.clone();

			*slot = previous.filter(|_| keeps);
			return shown;
		}

		let (mut reused, mut spare) = (None, None);

		if let Some(drawn) = previous.filter(|drawn| values.overwrites(&drawn.values)) {
			(reused, spare) = (drawn.spare, Some(drawn.shown));
		}

		let mut shown = reused.unwrap_or_else(|| base.clone());

		// 画面の要素や基準と共有していれば書き換えず、複製してから入れる。
		values.write(Rc::make_mut(&mut shown));
		*slot = keeps.then(|| Self {
			base: base.clone(),
			values,
			shown: shown.clone(),
			spare,
		});
		shown
	}

	/// 使い回すための領域だけを手放す。
	pub fn release_spare_memory(&mut self) {
		self.spare = None;
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::css::value::Length;

	/// プロパティの番号を返す。
	fn index(name: &str) -> usize {
		PROPERTIES
			.iter()
			.position(|property| property.name == name)
			.unwrap()
	}

	/// 1 つの値の一覧を作る。
	fn one(name: &str, value: Value) -> Values {
		let mut values = Values::default();

		values.set(index(name), value);
		values
	}

	/// 同じ値なら同じスタイルを返し、変わった値は 2 つ前の領域に入れる。
	#[test]
	fn unchanged_values_share_and_changed_values_reuse_the_older_style() {
		let base = Rc::new(Style::default());
		let mut slot = None;
		let first = Drawn::style(&mut slot, &base, one("opacity", Value::Number(0.25)), true);
		let same = Drawn::style(&mut slot, &base, one("opacity", Value::Number(0.25)), true);

		assert!(Rc::ptr_eq(&first, &same));
		let address = Rc::as_ptr(&first);

		drop((first, same));
		let second = Drawn::style(&mut slot, &base, one("opacity", Value::Number(0.5)), true);
		let third = Drawn::style(&mut slot, &base, one("opacity", Value::Number(0.75)), true);

		assert_eq!(Rc::as_ptr(&third), address);
		assert_eq!((second.paint.opacity, third.paint.opacity), (0.5, 0.75));
		// まだ見せているスタイルは書き換えない。
		let fourth = Drawn::style(&mut slot, &base, one("opacity", Value::Number(1.0)), false);

		assert_eq!((second.paint.opacity, fourth.paint.opacity), (0.5, 1.0));
		assert!(slot.is_none());
	}

	/// 値を書き込まない `none` では、前のフレームの値を残さない。
	#[test]
	fn unset_values_do_not_keep_an_older_frame() {
		let base = Rc::new(Style::default());
		let mut slot = None;

		for distance in [100.0, 200.0] {
			Drawn::style(
				&mut slot,
				&base,
				one("perspective", Value::Number(distance)),
				true,
			);
		}

		let unset = one("perspective", Value::Length(None::<Length>));

		assert_eq!(
			Drawn::style(&mut slot, &base, unset, true)
				.paint
				.perspective,
			None
		);
	}
}
