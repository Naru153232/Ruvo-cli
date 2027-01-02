//! `data-control` を持つ要素を、OS の操作部品にする。
//!
//! OS の部品は描画面より常に手前に出る。後から描いたものに隠れる部品と傾いた部品は、要素の中身を Ruvo が
//! 描く。どちらになっても配置は変わらない。アプリの CSS では切り替えない。Ruvo の描画は `native={false}` で選ぶ。

use std::collections::BTreeSet;
use std::rc::Rc;

use ruvo_platform::{
	Color, ColorScheme, Command, Control, ControlKind, NodeId, Overlay, OverlayContent, Projection,
	Rect, Transform,
};
use serde::Deserialize;

use super::Painter;
use super::extent::drawn;
use super::geometry::Geometry;
use crate::css::cascade::ACCENT;
use crate::css::color_mix;
use crate::css::style::Style;
use crate::css::token::{expand_vars, tokenize};
use crate::css::value;
use crate::tree::Node;

/// 重なりとみなす長さ。隣の部品の、文字の範囲の見積もりのずれを許す。
const TOUCH: f32 = 1.0;
/// 端より先へ引いたときの伸びは許し、それより大きい拡大や縮小は Ruvo が描く。
const SCALE: std::ops::RangeInclusive<f32> = 0.9..=1.1;

/// SDK が `data-control` に書く JSON。
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Spec {
	kind: String,
	variant: String,
	value: Option<f32>,
	text: String,
	placeholder: String,
	min: String,
	max: String,
	step: Option<u8>,
	items: Vec<String>,
	at_min: bool,
	at_max: bool,
	disabled: bool,
	tint: Option<String>,
	track: Option<String>,
	thumb: Option<String>,
}

/// 置いた部品。
struct Placed {
	node: NodeId,
	/// 重ねる表示の一覧での位置。
	overlay: usize,
	/// 輪と暦はスクロールバーが通っても OS の選択位置を保つ。
	picker: bool,
	/// これより後の命令は、部品より手前に描く。
	end: usize,
}

/// 描いている間に集めた部品。
#[derive(Default)]
pub struct Controls {
	/// 前に描いたときに隠れていた部品。Ruvo が描く。
	pub covered: BTreeSet<NodeId>,
	/// 効果を掛けている祖先の数。
	pub filters: usize,
	/// ホストが `tint` を変えられる部品と見せ方。
	tintable: Rc<[(ControlKind, &'static str)]>,
	placed: Vec<Placed>,
	/// スクロールバーのつまみを描く命令の位置。アプリが描く同じ形の要素と区別する。
	indicators: Vec<usize>,
}

impl Controls {
	/// 命令を `at` に `added` 個入れたときに、覚えた位置を直す。
	pub(super) fn shift(&mut self, at: usize, added: usize) {
		for placed in &mut self.placed {
			if placed.end > at {
				placed.end += added;
			}
		}

		for index in &mut self.indicators {
			if *index >= at {
				*index += added;
			}
		}
	}

	/// 先に置いた選択部品がなければ、つまみの位置を保存する必要はない。
	pub(crate) fn indicator(&mut self, index: usize) {
		if self.placed.iter().any(|placed| placed.picker) {
			self.indicators.push(index);
		}
	}

	/// 前に隠れていた部品から作る。
	pub fn new(covered: BTreeSet<NodeId>, tintable: Rc<[(ControlKind, &'static str)]>) -> Self {
		Self {
			covered,
			tintable,
			..Self::default()
		}
	}
}

/// 色を読む。`var()` と `currentColor` は、要素の値を使う。読めなければ `Err`。
fn color(text: Option<&str>, style: &Style) -> Result<Option<Color>, ()> {
	let Some(text) = text else {
		return Ok(None);
	};
	let tokens = tokenize(text)
		.and_then(|tokens| expand_vars(&tokens, &style.text.vars))
		.ok_or(())?;

	match &tokens[..] {
		[token] => value::color(token, style.text.visible_color())
			.map(Some)
			.ok_or(()),
		_ => Err(()),
	}
}

/// 要素の指定を読む。知らない種類や読めない色なら None。
fn read(text: &str, style: &Style, opacity: f32) -> Option<Control> {
	let spec: Spec = serde_json::from_str(text).ok()?;
	let color = |text: &Option<String>| color(text.as_deref(), style).ok();

	Some(Control {
		kind: ControlKind::parse(&spec.kind)?,
		variant: spec.variant,
		value: spec.value.filter(|value| value.is_finite()),
		text: spec.text,
		placeholder: spec.placeholder,
		min: spec.min,
		max: spec.max,
		step: spec.step.unwrap_or(1).max(1),
		items: spec.items,
		at_min: spec.at_min,
		at_max: spec.at_max,
		disabled: spec.disabled,
		opacity,
		tint: color(&spec.tint)?,
		track: color(&spec.track)?,
		thumb: color(&spec.thumb)?,
	})
}

/// 色の指定がない部品に使う `accent-color`。対象でない部品では `None`。
///
/// 終わりの分からない進行状況は、Ruvo の描画では動かないので OS の部品のままにする。
fn accent(control: &Control, style: &Style, scheme: ColorScheme) -> Option<Color> {
	let applies = match control.kind {
		ControlKind::Switch | ControlKind::Checkbox | ControlKind::Radio | ControlKind::Slider => {
			true
		}
		ControlKind::Progress | ControlKind::Ring => control.value.is_some(),
		_ => false,
	};

	if !applies || control.tint.is_some() {
		return None;
	}

	let tokens = expand_vars(style.text.vars.get(ACCENT)?, &style.text.vars)?;
	let tokens = color_mix::scheme_value(&tokens, scheme).unwrap_or(tokens);

	match &tokens[..] {
		[token] => value::color(token, style.text.visible_color()),
		_ => None,
	}
}

/// 傾きも大きな拡大もない変形かを返す。
fn is_upright(transform: &Projection) -> bool {
	transform
		.affine()
		.is_some_and(|Transform([a, b, c, d, ..])| {
			b.abs() < 1e-3 && c.abs() < 1e-3 && SCALE.contains(&a) && SCALE.contains(&d)
		})
}

/// 二つの範囲が、無視できない広さで重なるかを返す。
fn touches(a: &Rect, b: &Rect) -> bool {
	let both = a.intersect(b);

	both.width > TOUCH && both.height > TOUCH
}

impl Painter<'_> {
	/// `data-control` を持つ要素に OS の部品を重ね、要素の中身を描かなくてよいかを返す。
	pub(super) fn control(&mut self, id: NodeId, node: &Node, style: &Style, rect: Rect) -> bool {
		let Some(text) = node
			.element()
			.and_then(|element| element.text("data-control"))
		else {
			return false;
		};

		if style.text.hidden || self.controls.filters > 0 || !is_upright(&self.overlays.transform())
		{
			return false;
		}

		let Some(mut control) = read(text, style, self.overlays.alpha()) else {
			return false;
		};

		if let Some(accent) = accent(&control, style, self.viewport.color_scheme) {
			// ホストが色を変えられない部品は、`accent-color` の色で Ruvo が描く。
			let tintable = (self.controls.tintable.iter())
				.any(|(kind, variant)| *kind == control.kind && *variant == control.variant);

			if !tintable {
				return false;
			}

			control.tint = Some(accent);
		}
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);
		// OS が面を移動し、内容は Ruvo が描く。面自体の矩形を渡すと、中身を
		// スクロールしても位置がずれず、子やスクロールバーで印が隠れない。
		if control.kind == ControlKind::Sheet {
			// 標準の下シートは描画面ごと移る。背面のガラスとの重なりでシート内の
			// ガラスを通常描画に戻さない。命令はまだ分離前なので元の描画順を保てる。
			if self.native_glass && control.variant.is_empty() {
				self.overlays.hide_background_glass();
				self.layers = Default::default();
				if let Some(children) = &mut self.glass_children {
					children.clear();
				}
			}
			self.overlays
				.add(id, OverlayContent::Control(control), rect, screen);
			return false;
		}

		let picker = matches!(
			control.kind,
			ControlKind::Wheel
				| ControlKind::Date
				| ControlKind::Time
				| ControlKind::DateTime
				| ControlKind::Days
		);
		let overlay = self.overlays.len();
		let shown = (self.overlays).add(id, OverlayContent::Control(control), rect, screen);

		self.controls.placed.push(Placed {
			node: id,
			overlay,
			picker,
			end: self.commands.len(),
		});

		// 画面の外の部品は、どちらでも描かない。
		!(shown && self.controls.covered.contains(&id))
	}

	/// 中身を Ruvo が描き終えた部品の、終わりの位置を直す。
	pub(super) fn control_drawn(&mut self, id: NodeId) {
		if let Some(placed) = (self.controls.placed.iter_mut().rev()).find(|item| item.node == id) {
			placed.end = self.commands.len();
		}
	}
}

/// 後から描いたものに隠れる部品の表示を消し、その番号を返す。
pub(super) fn hide_covered(
	controls: &Controls,
	commands: &[Command],
	overlays: &mut [Overlay],
) -> BTreeSet<NodeId> {
	let mut covered = BTreeSet::new();

	if controls.placed.is_empty() {
		return covered;
	}

	for placed in &controls.placed {
		let clip = overlays[placed.overlay].clip;
		// 固定の要素に隠れるものは、一覧を作るときに見えなくなっている。
		let is_shown = clip.width > 0.0 && clip.height > 0.0;
		let under_glass = (overlays[placed.overlay + 1..].iter()).any(|other| {
			matches!(other.content, OverlayContent::Glass { .. }) && touches(&other.clip, &clip)
		});

		if is_shown && (!overlays[placed.overlay].visible || under_glass) {
			covered.insert(placed.node);
		}
	}

	let first = controls.placed.iter().map(|placed| placed.end).min();
	let mut geometry = Geometry::default();

	for (index, command) in commands.iter().enumerate() {
		geometry.update(command);

		if Some(index) < first {
			continue;
		}

		let Some(rect) = drawn(command) else {
			continue;
		};
		let rect = geometry.visible(rect);
		let indicator = controls.indicators.binary_search(&index).is_ok();

		for placed in controls.placed.iter().filter(|placed| placed.end <= index) {
			// つまみは操作を受けない。通過のたびに輪や暦の中身を別の表示へ切り替えない。
			if indicator && placed.picker {
				continue;
			}

			if touches(&overlays[placed.overlay].clip, &rect) {
				covered.insert(placed.node);
			}
		}
	}

	for placed in &controls.placed {
		if covered.contains(&placed.node) {
			overlays[placed.overlay].visible = false;
		}
	}

	covered
}
