//! スクロールする要素の属性(`scrollEnabled`、`bounces`、位置の吸着など)の読み取り。
//! 属性のない要素は、これまでどおりの動きになる。

use ruvo_platform::{NodeId, Point};
use serde_json::Value;

use crate::css::style::Overscroll;
use crate::tree::{ElementData, Tree};

/// 吸着する位置の決め方。
pub(super) enum Snap {
	/// 枠の大きさごと。
	Page,
	/// 一定の間隔ごと。
	Interval(f32),
	/// 指定した位置。小さい順。
	Offsets(Vec<f32>),
}

/// 枠の中で、吸着する位置を合わせる所。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Align {
	Start,
	Center,
	End,
}

/// 要素の属性を返す。
fn element(tree: &Tree, id: NodeId) -> Option<&ElementData> {
	tree.get(id)?.element()
}

/// 真偽の属性を返す。指定がなければ `None`。
fn boolean(tree: &Tree, id: NodeId, name: &str) -> Option<bool> {
	match element(tree, id)?.props.get(name)? {
		Value::Bool(value) => Some(*value),
		Value::String(value) => Some(value != "false"),
		_ => None,
	}
}

/// 有限の数の属性を返す。
fn number(tree: &Tree, id: NodeId, name: &str) -> Option<f32> {
	let value = element(tree, id)?.props.get(name)?;
	let number = match value {
		Value::String(text) => text.trim().parse().ok()?,
		_ => value.as_f64()? as f32,
	};

	number.is_finite().then_some(number)
}

/// 文字列の属性を返す。
fn text<'a>(tree: &'a Tree, id: NodeId, name: &str) -> Option<&'a str> {
	element(tree, id)?.text(name)
}

/// 指やホイールで動かせるか。`ref` からの操作は、この指定に関係なく動く。
pub(super) fn enabled(tree: &Tree, id: NodeId) -> bool {
	boolean(tree, id, "scrollEnabled") != Some(false)
}

/// 端より先へ引けるか。
pub(super) fn bounces(tree: &Tree, id: NodeId) -> bool {
	let held = tree.get(id).is_some_and(|node| {
		let style = &node.style.layout;

		style.overscroll_x == Overscroll::None || style.overscroll_y == Overscroll::None
	});

	!held
		&& boolean(tree, id, "bounces") != Some(false)
		&& text(tree, id, "overScrollMode") != Some("never")
}

/// 中身が収まる向きにも引けるかを、横と縦で返す。
pub(super) fn always_bounces(tree: &Tree, id: NodeId) -> (bool, bool) {
	let always = text(tree, id, "overScrollMode") == Some("always");

	(
		boolean(tree, id, "alwaysBounceHorizontal") == Some(true),
		boolean(tree, id, "alwaysBounceVertical").unwrap_or(always),
	)
}

/// 横と縦のスクロールバーを出すか。
pub(super) fn indicators(tree: &Tree, id: NodeId) -> (bool, bool) {
	(
		boolean(tree, id, "showsHorizontalScrollIndicator") != Some(false),
		boolean(tree, id, "showsVerticalScrollIndicator") != Some(false),
	)
}

/// 動かしていない間もスクロールバーを出すか。
pub(crate) fn persistent_bar(tree: &Tree, id: NodeId) -> bool {
	boolean(tree, id, "persistentScrollbar") == Some(true)
}

/// スクロールバーの色の指定。
pub(super) fn indicator_style(tree: &Tree, id: NodeId) -> Option<&str> {
	text(tree, id, "indicatorStyle")
}

/// ドラッグを始めたときに、キーボードを閉じるか。
pub(crate) fn dismisses_keyboard(tree: &Tree, id: NodeId) -> bool {
	text(tree, id, "keyboardDismissMode") == Some("on-drag")
}

/// 慣性が弱まる時間の定数を返す。指定がなければ `normal`。
///
/// 数値は React Native と同じく、1ミリ秒ごとに残る速さの割合。
pub(super) fn decay(tree: &Tree, id: NodeId, normal: f32) -> f32 {
	if text(tree, id, "decelerationRate") == Some("fast") {
		return -1.0 / 0.99_f32.ln();
	}

	match number(tree, id, "decelerationRate") {
		Some(rate) if rate > 0.0 && rate < 1.0 => -1.0 / rate.ln(),
		_ => normal,
	}
}

/// 吸着の指定を返す。`pagingEnabled` より `snapToOffsets`、`snapToInterval` が勝つ。
pub(super) fn snap(tree: &Tree, id: NodeId) -> Option<Snap> {
	if let Some(list) = text(tree, id, "snapToOffsets") {
		let mut offsets: Vec<f32> = list
			.split(',')
			.filter_map(|value| value.trim().parse().ok())
			.filter(|value: &f32| value.is_finite())
			.collect();

		crate::sort::by(&mut offsets, f32::total_cmp);

		if !offsets.is_empty() {
			return Some(Snap::Offsets(offsets));
		}
	}

	if let Some(interval) = number(tree, id, "snapToInterval").filter(|value| *value >= 1.0) {
		return Some(Snap::Interval(interval));
	}

	(boolean(tree, id, "pagingEnabled") == Some(true)).then_some(Snap::Page)
}

/// 吸着する位置を合わせる所。
pub(super) fn align(tree: &Tree, id: NodeId) -> Align {
	match text(tree, id, "snapToAlignment") {
		Some("center") => Align::Center,
		Some("end") => Align::End,
		_ => Align::Start,
	}
}

/// 1回の操作で、隣の位置までしか進まないか。
pub(super) fn one_step(tree: &Tree, id: NodeId) -> bool {
	boolean(tree, id, "disableIntervalMomentum") == Some(true)
}

/// 指定した位置の外(先頭より前と末尾より後)でも吸着するかを返す。
pub(super) fn snap_ends(tree: &Tree, id: NodeId) -> (bool, bool) {
	(
		boolean(tree, id, "snapToStart") != Some(false),
		boolean(tree, id, "snapToEnd") != Some(false),
	)
}

/// 枠の大きさごとに止める要素か。
pub(super) fn is_paged(tree: &Tree, id: NodeId) -> bool {
	matches!(snap(tree, id), Some(Snap::Page))
}

/// 1つの向きの吸着の条件。
pub(super) struct Axis {
	/// 今の位置。
	pub now: f32,
	/// 吸着しないときに止まる位置。
	pub end: f32,
	/// 動かせる範囲。
	pub min: f32,
	pub max: f32,
	/// 枠の大きさ。
	pub view: f32,
	/// 属性に関係なく、隣の位置までしか進まないか。
	pub single: bool,
}

/// 吸着する位置を返す。吸着せずに流してよければ `None`。
pub(super) fn target(tree: &Tree, id: NodeId, axis: &Axis) -> Option<f32> {
	let snap = snap(tree, id)?;
	let Axis {
		now,
		end,
		min,
		max,
		view,
		single,
	} = *axis;
	let direction = end - now;
	let single = single || matches!(snap, Snap::Page) || one_step(tree, id);
	let found = match snap {
		Snap::Offsets(mut offsets) => {
			let (start, finish) = snap_ends(tree, id);

			// 端の吸着を外すと、指定した位置の外では自由に止まる。
			if !start && end < offsets[0] || !finish && end > *offsets.last()? {
				return None;
			}

			if start {
				offsets.push(min);
			}

			if finish {
				offsets.push(max);
			}

			let distance = |to: &f32| (to - end).abs();
			let ahead = |to: &&f32| direction == 0.0 || (**to - now) * direction > 0.5;
			let nearest = |a: &&f32, b: &&f32| distance(a).total_cmp(&distance(b));

			match single && direction != 0.0 {
				// 進む向きで、今の位置に一番近い所。
				true => offsets
					.iter()
					.filter(ahead)
					.min_by(|a, b| (*a - now).abs().total_cmp(&(*b - now).abs()))
					.copied()
					.unwrap_or(now),
				false => *offsets.iter().min_by(nearest)?,
			}
		}
		Snap::Page => step_target(view, 0.0, now, end, single),
		Snap::Interval(interval) => {
			let shift = match align(tree, id) {
				Align::Start => 0.0,
				Align::Center => -(view - interval) / 2.0,
				Align::End => -(view - interval),
			};

			step_target(interval, shift, now, end, single)
		}
	};

	Some(found.clamp(min, max.max(min)))
}

/// `shift + k * step` の位置から選ぶ。`single` なら今の位置の隣まで。
fn step_target(step: f32, shift: f32, now: f32, end: f32, single: bool) -> f32 {
	if step <= 0.0 {
		return end;
	}

	let at = |index: f32| shift + index * step;
	let index = |value: f32| (value - shift) / step;

	if !single || end == now {
		return at(index(end).round());
	}

	match end > now {
		true => at((index(now) + 0.001).floor() + 1.0),
		false => at((index(now) - 0.001).ceil() - 1.0),
	}
}

/// 位置の成分を向きごとに取り出す。
pub(super) fn component(point: Point, horizontal: bool) -> f32 {
	match horizontal {
		true => point.x,
		false => point.y,
	}
}
