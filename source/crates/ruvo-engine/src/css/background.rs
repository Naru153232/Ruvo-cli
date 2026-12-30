//! 背景の画像とグラデーション。`background` と `background-*` のうち、色の他を扱う。

use std::rc::Rc;

use ruvo_platform::Color;

use super::apply::{Context, color, keyword, single};
use super::apply_paint::is_wide;
use super::color_space;
use super::style::{PaintStyle, Style};
use super::token::Tok;
use super::value::{Length, angle};
use crate::motion::property::mix_color;

/// 繰り返すグラデーションで、色の並びを写す回数の上限。
const MAX_REPEATS: usize = 1000;
/// 色の中間点を、直線でつないで近づけるときの分け方。
const HINT_STEPS: u8 = 8;

/// 背景の画像の値。項目ごとに別々の数だけ書けるので、足りない分は前から繰り返して使う。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Backgrounds {
	/// 手前にあるものから順に並べる。
	pub images: Vec<BackgroundImage>,
	/// 空のときは、どの項目も初期値になる。
	pub positions: Vec<[Length; 2]>,
	pub sizes: Vec<BackgroundSize>,
	pub repeats: Vec<[Repeat; 2]>,
	pub origins: Vec<BoxArea>,
	pub clips: Vec<BoxArea>,
	pub attachments: Vec<Attachment>,
}

/// 背景の画像1枚の種類。
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BackgroundImage {
	#[default]
	None,
	/// `url()` の指定先。
	Url(Rc<str>),
	Gradient(Rc<Gradient>),
}

/// 背景の画像1枚の大きさ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackgroundSize {
	Cover,
	Contain,
	/// 横と縦。`None` は `auto`。
	Lengths([Option<Length>; 2]),
}

impl Default for BackgroundSize {
	/// `auto` を返す。
	fn default() -> Self {
		Self::Lengths([None; 2])
	}
}

/// 1つの軸での、画像の繰り返し方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Repeat {
	#[default]
	Repeat,
	/// 収まる数だけを、間を空けて並べる。
	Space,
	/// 枠にちょうど収まる大きさに変えて並べる。
	Round,
	Once,
}

/// 背景を置く、または見せる範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxArea {
	Border,
	Padding,
	Content,
	/// 要素の文字の形。見せる範囲だけに使う。
	Text,
}

/// 背景の、スクロールへの従い方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Attachment {
	/// 要素に固定する。
	#[default]
	Scroll,
	/// 中身と一緒に動かす。
	Local,
	/// 画面に固定する。
	Fixed,
}

/// 1枚の背景の、そろった指定。
#[derive(Debug, Clone, PartialEq)]
pub struct Layer<'a> {
	pub image: &'a BackgroundImage,
	pub position: [Length; 2],
	pub size: BackgroundSize,
	pub repeat: [Repeat; 2],
	pub origin: BoxArea,
	pub clip: BoxArea,
	pub attachment: Attachment,
	/// `mask` の画像か。不透明な枠線の下でも省かずに描く。
	pub is_mask: bool,
}

/// 一覧の値を、足りなければ前から繰り返して返す。
fn cycled<T: Copy>(list: &[T], index: usize) -> Option<T> {
	list.get(index % list.len().max(1)).copied()
}

impl Backgrounds {
	/// 画像を、奥にあるものから順に返す。
	pub fn layers(&self) -> impl Iterator<Item = Layer<'_>> {
		self.images
			.iter()
			.enumerate()
			.rev()
			.map(|(index, image)| Layer {
				image,
				position: cycled(&self.positions, index).unwrap_or_default(),
				size: cycled(&self.sizes, index).unwrap_or_default(),
				repeat: cycled(&self.repeats, index).unwrap_or_default(),
				origin: cycled(&self.origins, index).unwrap_or(BoxArea::Padding),
				clip: cycled(&self.clips, index).unwrap_or(BoxArea::Border),
				attachment: cycled(&self.attachments, index).unwrap_or_default(),
				is_mask: false,
			})
	}

	/// 背景の色を塗る範囲を返す。色は、最も奥の画像と同じ範囲を使う。
	pub fn color_clip(&self) -> BoxArea {
		cycled(&self.clips, self.images.len().saturating_sub(1)).unwrap_or(BoxArea::Border)
	}

	/// 読み込む画像の指定先を返す。
	pub fn urls(&self) -> impl Iterator<Item = &Rc<str>> {
		self.images.iter().filter_map(|image| match image {
			BackgroundImage::Url(url) => Some(url),
			_ => None,
		})
	}

	/// 描く画像があるかを返す。
	pub fn has_images(&self) -> bool {
		(self.images.iter()).any(|image| *image != BackgroundImage::None)
	}
}

impl PaintStyle {
	/// 背景の画像の値を書き換える。すべて初期値に戻れば、持たない状態にする。
	pub fn edit_backgrounds(&mut self, edit: impl FnOnce(&mut Backgrounds)) {
		let mut value = self.backgrounds.take().unwrap_or_default();

		edit(Rc::make_mut(&mut value));
		self.backgrounds = (*value != Backgrounds::default()).then_some(value);
	}

	/// 背景とマスクに使う画像の指定先を返す。
	pub fn background_urls(&self) -> impl Iterator<Item = &Rc<str>> {
		let mask = self.mask.iter().filter_map(|mask| mask.images.as_ref());

		self.backgrounds
			.iter()
			.chain(mask)
			.flat_map(|value| value.urls())
	}

	/// 背景に画像かグラデーションがあるかを返す。
	pub fn has_background_image(&self) -> bool {
		self.backgrounds
			.as_ref()
			.is_some_and(|value| value.has_images())
	}
}

/// 線形グラデーションの向き。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientLine {
	/// 上向きを0とする時計回りの角度(ラジアン)。
	Angle(f32),
	/// 向かう先の角。角度は枠の縦横比で変わる。
	Corner { right: bool, bottom: bool },
}

impl GradientLine {
	/// 枠の大きさが決まったときの角度を返す。
	pub fn angle(self, width: f32, height: f32) -> f32 {
		match self {
			Self::Angle(angle) => angle,
			// 中間の色の線が、隣り合う2つの角を通る向きにする。
			Self::Corner { right, bottom } => {
				let across = if right { height } else { -height };
				let up = if bottom { -width } else { width };

				across.atan2(up)
			}
		}
	}
}

/// 円形グラデーションの大きさ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialSize {
	/// 枠の辺か角に合わせる。
	Reach {
		/// 半径を遠い辺や角に合わせるか。`false` は近い方。
		farthest: bool,
		/// 半径を角に合わせるか。`false` は辺。
		corner: bool,
	},
	/// 横と縦の半径。
	Radii([Length; 2]),
}

/// 円形グラデーションの形。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radial {
	pub circle: bool,
	pub size: RadialSize,
	/// 枠の左上からの中心の位置。
	pub at: [Length; 2],
}

/// 中心のまわりを1周するグラデーションの、始まりの角度と中心。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conic {
	/// 上向きを0とする時計回りの角度(ラジアン)。
	pub from: f32,
	/// 枠の左上からの中心の位置。
	pub at: [Length; 2],
}

/// 書かれた色の1つ。色がなければ、前後の色の中間の位置を表す。
type Stop = (Option<Length>, Option<Color>);

/// グラデーション。
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
	pub line: GradientLine,
	/// `radial-gradient()` の形と中心。`None` は線形。
	pub radial: Option<Radial>,
	/// `conic-gradient()` の角度と中心。色の位置は、1周を100%とする割合になる。
	pub conic: Option<Conic>,
	stops: Vec<Stop>,
	/// 新しい書き方の色を含み、Oklab で混ぜるか。
	oklab: bool,
	repeating: bool,
}

impl Gradient {
	/// 色の線の長さから、色の位置と色を求める。位置は0からの昇順で、円形では `end` まで続く。
	pub fn stops_at(&self, length: f32, end: f32) -> Vec<(f32, Color)> {
		let length = length.max(f32::MIN_POSITIVE);
		let stops = (self.stops.iter())
			.map(|(at, color)| (at.map(|at| at.resolve(length) / length), *color));
		let stops = with_hints(fill_stops(stops.collect()));
		let stops = match self.oklab {
			true => color_space::oklab_stops(&stops),
			false => stops,
		};
		let stops = match self.repeating {
			true => repeated(&stops, end),
			false => stops,
		};

		visible_stops(stops, self.radial.is_some())
	}
}

const BOXES: &[(&str, BoxArea)] = &[
	("border-box", BoxArea::Border),
	("padding-box", BoxArea::Padding),
	("content-box", BoxArea::Content),
];
/// 見せる範囲だけに書ける値。
const CLIPS: &[(&str, BoxArea)] = &[
	("border-box", BoxArea::Border),
	("padding-box", BoxArea::Padding),
	("content-box", BoxArea::Content),
	("text", BoxArea::Text),
];
const ATTACHMENTS: &[(&str, Attachment)] = &[
	("scroll", Attachment::Scroll),
	("local", Attachment::Local),
	("fixed", Attachment::Fixed),
];
const REPEATS: &[(&str, Repeat)] = &[
	("repeat", Repeat::Repeat),
	("space", Repeat::Space),
	("round", Repeat::Round),
	("no-repeat", Repeat::Once),
];
/// 位置を表す語。横か縦のどちらか一方でだけ使えるものは、その軸の番号を持つ。
const SIDES: &[(&str, (Option<usize>, f32))] = &[
	("left", (Some(0), 0.0)),
	("right", (Some(0), 1.0)),
	("top", (Some(1), 0.0)),
	("bottom", (Some(1), 1.0)),
	("center", (None, 0.5)),
];

/// `,` で区切った値を1つずつ読む。1つでも読めなければ `None`。
fn list<T>(value: &[Tok], read: impl FnMut(&[Tok]) -> Option<T>) -> Option<Vec<T>> {
	value
		.split(|token| *token == Tok::Comma)
		.map(read)
		.collect()
}

/// 色の他の背景のプロパティを反映する。知らない名前なら `None`。
pub(super) fn background(
	style: &mut Style,
	name: &str,
	value: &[Tok],
	cx: &Context<'_>,
) -> Option<Option<()>> {
	/// 読めた一覧で、1つの項目を置き換える。
	macro_rules! replace {
		($field:ident, $read:expr) => {
			list(value, $read).map(|list| style.paint.edit_backgrounds(|value| value.$field = list))
		};
	}

	let axis = |name: &str| usize::from(name.ends_with('y'));

	Some(match name {
		"background" => shorthand(style, value, cx),
		"background-image" => list(value, |part| image(style, single(part)?, cx))
			.map(|list| style.paint.edit_backgrounds(|value| value.images = list)),
		"background-position" => replace!(positions, |part| position(part, cx)),
		"background-position-x" | "background-position-y" => {
			let axis = axis(name);

			list(value, |part| position_on(part, axis, cx)).map(|list| {
				style.paint.edit_backgrounds(|value| {
					let old = std::mem::take(&mut value.positions);
					let count = list.len().max(old.len());

					value.positions = (0..count)
						.map(|index| {
							let mut both = cycled(&old, index).unwrap_or_default();

							both[axis] = list[index % list.len()];
							both
						})
						.collect();
				});
			})
		}
		"background-size" => replace!(sizes, |part| size(part, cx)),
		"background-repeat" => replace!(repeats, repeat),
		"background-origin" => replace!(origins, |part| keyword(part, BOXES)),
		"background-clip" | "-webkit-background-clip" => {
			replace!(clips, |part| keyword(part, CLIPS))
		}
		"background-attachment" => replace!(attachments, |part| keyword(part, ATTACHMENTS)),
		_ => return None,
	})
}

/// `background` の省略形を読む。色は最後の1枚にだけ書ける。
fn shorthand(style: &mut Style, value: &[Tok], cx: &Context<'_>) -> Option<()> {
	let count = value.split(|token| *token == Tok::Comma).count();
	let mut result = Backgrounds::default();
	let mut fill = None;

	for (index, part) in value.split(|token| *token == Tok::Comma).enumerate() {
		let is_last = index + 1 == count;
		let (mut picture, mut places, mut attachment) = (None, Vec::new(), None);
		let mut repeats: Vec<Tok> = Vec::new();
		let mut areas = Vec::new();
		let mut clips_text = false;
		let mut measured = None;
		let mut tokens = part.iter().peekable();

		if part.is_empty() {
			return None;
		}

		while let Some(token) = tokens.next() {
			let one = std::slice::from_ref(token);

			if *token == Tok::Delim('/') {
				// 大きさは、位置のすぐ後に書く。
				let mut sizes = Vec::new();

				while let Some(next) = tokens.next_if(|next| sizes.len() < 2 && is_size(next, cx)) {
					sizes.push(next.clone());
				}

				if places.is_empty() || measured.is_some() {
					return None;
				}

				measured = Some(size(&sizes, cx)?);
			} else if let Some(area) = keyword(one, BOXES) {
				areas.push(area);
			} else if token.is("text") && !clips_text {
				clips_text = true;
			} else if let Some(value) = keyword(one, ATTACHMENTS) {
				attachment = Some(value);
			} else if keyword(one, REPEATS).is_some()
				|| token.is("repeat-x")
				|| token.is("repeat-y")
			{
				repeats.push(token.clone());
			} else if keyword(one, SIDES).is_some() || cx.units.length(token).is_some() {
				places.push(token.clone());
			} else if let Some(value) = image(style, token, cx) {
				picture = Some(value);
			} else if is_last && fill.is_none() {
				fill = Some((color(style, token)?, is_wide(style, token)));
			} else {
				return None;
			}
		}

		let mut areas = areas.into_iter();
		let origin = areas.next();

		result.images.push(picture.unwrap_or_default());
		result.positions.push(match places.is_empty() {
			true => Default::default(),
			false => position(&places, cx)?,
		});
		result.sizes.push(measured.unwrap_or_default());
		result.repeats.push(match repeats.is_empty() {
			true => Default::default(),
			false => repeat(&repeats)?,
		});
		result.origins.push(origin.unwrap_or(BoxArea::Padding));
		// 1つだけ書いた範囲は、置く範囲と見せる範囲の両方に使う。
		result.clips.push(match clips_text {
			true => BoxArea::Text,
			false => areas.next().or(origin).unwrap_or(BoxArea::Border),
		});
		result.attachments.push(attachment.unwrap_or_default());

		if areas.next().is_some() {
			return None;
		}
	}

	let (color, wide) = fill.unwrap_or((Color::TRANSPARENT, false));
	let is_plain = !result.has_images() && result.color_clip() == BoxArea::Border;

	style.paint.background = color;
	style.paint.wide_background = wide;
	style.paint.backgrounds = (!is_plain).then(|| Rc::new(result));
	Some(())
}

/// 画像を1つ読む。
fn image(style: &Style, token: &Tok, cx: &Context<'_>) -> Option<BackgroundImage> {
	if token.is("none") {
		return Some(BackgroundImage::None);
	}

	match token {
		Tok::Func(name, args) if &**name == "url" => match args.as_slice() {
			[Tok::Str(url)] => Some(BackgroundImage::Url(url.clone())),
			_ => None,
		},
		_ => gradient(style, token, cx).map(|value| BackgroundImage::Gradient(Rc::new(value))),
	}
}

/// 大きさの値になる語かを返す。
fn is_size(token: &Tok, cx: &Context<'_>) -> bool {
	token.is("cover") || token.is("contain") || cx.auto_length(token).is_some()
}

/// `background-size` の1枚分を読む。
fn size(part: &[Tok], cx: &Context<'_>) -> Option<BackgroundSize> {
	let read = |token: &Tok| match token.is("auto") {
		true => Some(None),
		false => cx.positive(token).map(Some),
	};

	Some(match part {
		[one] if one.is("cover") => BackgroundSize::Cover,
		[one] if one.is("contain") => BackgroundSize::Contain,
		[across] => BackgroundSize::Lengths([read(across)?, None]),
		[across, down] => BackgroundSize::Lengths([read(across)?, read(down)?]),
		_ => return None,
	})
}

/// `background-repeat` の1枚分を読む。
fn repeat(part: &[Tok]) -> Option<[Repeat; 2]> {
	match part {
		[one] if one.is("repeat-x") => Some([Repeat::Repeat, Repeat::Once]),
		[one] if one.is("repeat-y") => Some([Repeat::Once, Repeat::Repeat]),
		[_] => keyword(part, REPEATS).map(|value| [value; 2]),
		[across, down] => Some([
			keyword(std::slice::from_ref(across), REPEATS)?,
			keyword(std::slice::from_ref(down), REPEATS)?,
		]),
		_ => None,
	}
}

/// 端の語と、そこから内側への長さを、1つの位置にする。
fn from_side(side: f32, inward: Length) -> Length {
	match side == 1.0 {
		// 終わりの端からは、逆向きに測る。
		true => Length::linear(-inward.px, 1.0 - inward.percent),
		false => Length::linear(inward.px, side + inward.percent),
	}
}

/// 1つの軸だけの位置を読む。`right 10px` のように、端からの長さも書ける。
fn position_on(part: &[Tok], axis: usize, cx: &Context<'_>) -> Option<Length> {
	let side = |token: &Tok| {
		keyword(std::slice::from_ref(token), SIDES)
			.filter(|(own, _)| own.is_none_or(|own| own == axis))
			.map(|(_, side)| side)
	};

	match part {
		[one] => match side(one) {
			Some(side) => Some(Length::percent(side)),
			None => cx.units.length(one),
		},
		[edge, inward] if !edge.is("center") => {
			Some(from_side(side(edge)?, cx.units.length(inward)?))
		}
		_ => None,
	}
}

/// 横と縦の位置を読む。`center`、`10px 20%`、`right 10px bottom 20px` などの形がある。
pub(super) fn position(part: &[Tok], cx: &Context<'_>) -> Option<[Length; 2]> {
	let half = Length::percent(0.5);
	let axis_of = |token: &Tok| keyword(std::slice::from_ref(token), SIDES).map(|(axis, _)| axis);

	match part {
		[one] => match axis_of(one) {
			Some(Some(1)) => Some([half, position_on(part, 1, cx)?]),
			_ => Some([position_on(part, 0, cx)?, half]),
		},
		[first, second] => {
			let is_turned = axis_of(first) == Some(Some(1)) || axis_of(second) == Some(Some(0));
			let (across, down) = if is_turned {
				(second, first)
			} else {
				(first, second)
			};

			Some([
				position_on(std::slice::from_ref(across), 0, cx)?,
				position_on(std::slice::from_ref(down), 1, cx)?,
			])
		}
		[_, _, _] | [_, _, _, _] => {
			// 2つ目の端の語から後ろが、もう一方の軸になる。
			let split = 1 + part[1..]
				.iter()
				.position(|token| axis_of(token).is_some())?;
			let (first, second) = part.split_at(split);
			let is_turned = axis_of(&first[0])? == Some(1) || axis_of(&second[0])? == Some(0);
			let (across, down) = if is_turned {
				(second, first)
			} else {
				(first, second)
			};

			Some([position_on(across, 0, cx)?, position_on(down, 1, cx)?])
		}
		_ => None,
	}
}

/// グラデーションの関数を読む。
fn gradient(style: &Style, token: &Tok, cx: &Context<'_>) -> Option<Gradient> {
	let Tok::Func(name, args) = token else {
		return None;
	};
	let (kind, repeating) = match name.strip_prefix("repeating-") {
		Some(kind) => (kind, true),
		None => (&**name, false),
	};
	let (radial, is_conic) = match kind {
		"linear-gradient" => (false, false),
		"radial-gradient" => (true, false),
		"conic-gradient" => (false, true),
		_ => return None,
	};

	let mut parts = args.split(|token| *token == Tok::Comma).peekable();
	let direction = match radial || is_conic {
		true => None,
		false => parts.peek().and_then(|part| gradient_line(part)),
	};
	// 先頭が色でなければ、形と中心の指定。
	let first = parts.peek().and_then(|part| part.first());
	let has_shape =
		(radial || is_conic) && first.is_some_and(|token| color(style, token).is_none());
	let shape = match (radial, has_shape) {
		(false, _) => None,
		(true, false) => Some(radial_shape(&[], cx)?),
		(true, true) => Some(radial_shape(parts.peek()?, cx)?),
	};
	let conic = match (is_conic, has_shape) {
		(false, _) => None,
		(true, false) => Some(conic_shape(&[], cx)?),
		(true, true) => Some(conic_shape(parts.peek()?, cx)?),
	};
	let place = |token: &Tok| match is_conic {
		true => conic_place(token, cx),
		false => cx.units.length(token),
	};

	if direction.is_some() || has_shape {
		parts.next();
	}

	let mut stops: Vec<Stop> = Vec::new();
	// 新しい書き方の色が1つでもあれば、すべての色をOklabで混ぜる。
	let mut uses_oklab = false;

	for part in parts {
		// 長さだけなら、前後の色の中間の位置。色の間にだけ書ける。
		if let [only] = part
			&& let Some(at) = place(only)
		{
			if stops.last().is_none_or(|(_, color)| color.is_none()) {
				return None;
			}

			stops.push((Some(at), None));
			continue;
		}

		let (first, positions) = part.split_first()?;
		let wide = color_space::oklab_mixed(first);

		uses_oklab |= wide.is_some();

		let color = match wide {
			Some(color) => color,
			None => color(style, first)?,
		};

		if positions.is_empty() {
			stops.push((None, Some(color)));
		}

		if positions.len() > 2 {
			return None;
		}

		for position in positions {
			stops.push((Some(place(position)?), Some(color)));
		}
	}

	let colors = stops.iter().filter(|(_, color)| color.is_some()).count();

	if colors < 2 || stops.last()?.1.is_none() {
		return None;
	}

	Some(Gradient {
		line: direction.unwrap_or(GradientLine::Angle(std::f32::consts::PI)),
		radial: shape,
		conic,
		stops,
		oklab: uses_oklab,
		repeating,
	})
}

/// `from 45deg at 50% 0` のような指定を読む。
fn conic_shape(tokens: &[Tok], cx: &Context<'_>) -> Option<Conic> {
	let (from, rest) = match tokens {
		[first, turn, rest @ ..] if first.is("from") => (angle(turn)?, rest),
		rest => (0.0, rest),
	};
	let at = match rest {
		[] => [Length::percent(0.5); 2],
		[first, place @ ..] if first.is("at") => position(place, cx)?,
		_ => return None,
	};

	Some(Conic { from, at })
}

/// 1周の中での色の位置を、角度か割合で読む。
fn conic_place(token: &Tok, cx: &Context<'_>) -> Option<Length> {
	match angle(token) {
		Some(turn) => Some(Length::percent(turn / std::f32::consts::TAU)),
		None => (cx.units.length(token)).filter(|place| {
			place.px == 0.0 && (place.has_percent() || matches!(token, Tok::Percent(_)))
		}),
	}
}

/// `circle closest-side at 50% 0` や `40px 20px` のような指定を読む。
fn radial_shape(tokens: &[Tok], cx: &Context<'_>) -> Option<Radial> {
	let place = tokens.iter().position(|token| token.is("at"));
	let (shape, at) = match place {
		Some(index) => (&tokens[..index], position(&tokens[index + 1..], cx)?),
		None => (tokens, [Length::percent(0.5); 2]),
	};
	let (mut circle, mut reach, mut radii) = (None, None, Vec::new());

	for token in shape {
		if token.is("circle") || token.is("ellipse") {
			if circle.replace(token.is("circle")).is_some() {
				return None;
			}

			continue;
		}

		let named = match token.ident() {
			Some("closest-side") => Some((false, false)),
			Some("closest-corner") => Some((false, true)),
			Some("farthest-side") => Some((true, false)),
			Some("farthest-corner") => Some((true, true)),
			_ => None,
		};

		match named {
			Some(named) => reach = Some(named),
			None => radii.push(cx.positive(token)?),
		}
	}

	let size = match (radii.as_slice(), reach) {
		([], reach) => {
			let (farthest, corner) = reach.unwrap_or((true, true));

			RadialSize::Reach { farthest, corner }
		}
		// 円の半径には、割合を使えない。
		([radius], None) if circle != Some(false) && !radius.has_percent() => {
			circle = Some(true);
			RadialSize::Radii([*radius; 2])
		}
		([across, down], None) if circle != Some(true) => RadialSize::Radii([*across, *down]),
		_ => return None,
	};

	Some(Radial {
		circle: circle.unwrap_or(false),
		size,
		at,
	})
}

/// `to right` や `45deg` を向きにする。
fn gradient_line(tokens: &[Tok]) -> Option<GradientLine> {
	if let [token] = tokens {
		return angle(token).map(GradientLine::Angle);
	}

	let (first, sides) = tokens.split_first()?;

	if !first.is("to") {
		return None;
	}

	let has = |name: &str| sides.iter().any(|token| token.is(name));
	let corner = |right, bottom| Some(GradientLine::Corner { right, bottom });
	let degrees: f32 = match (has("top"), has("right"), has("bottom"), has("left")) {
		(true, true, false, false) => return corner(true, false),
		(false, true, true, false) => return corner(true, true),
		(false, false, true, true) => return corner(false, true),
		(true, false, false, true) => return corner(false, false),
		(true, false, false, false) => 0.0,
		(false, true, false, false) => 90.0,
		(false, false, true, false) => 180.0,
		(false, false, false, true) => 270.0,
		_ => return None,
	};

	Some(GradientLine::Angle(degrees.to_radians()))
}

/// 省略された位置を等間隔に埋め、昇順にそろえる。位置は0より前や1より後にもなる。
fn fill_stops<T: Copy>(mut stops: Vec<(Option<f32>, T)>) -> Vec<(f32, T)> {
	let last = stops.len() - 1;
	let low = f32::NEG_INFINITY;

	stops[0].0.get_or_insert(0.0);
	stops[last].0.get_or_insert(1.0);
	let mut out: Vec<(f32, T)> = Vec::with_capacity(stops.len());

	for (index, (position, color)) in stops.iter().enumerate() {
		let previous = out.last().map_or(low, |stop| stop.0);
		let position = position.unwrap_or_else(|| {
			let (ahead, end) = stops[index..]
				.iter()
				.enumerate()
				.find_map(|(ahead, stop)| Some((ahead, stop.0?)))
				.unwrap_or((1, 1.0));

			// 後ろの位置が前より小さければ、前の位置に詰める。
			previous + (end.max(previous) - previous) / (ahead + 1) as f32
		});

		out.push((position.max(previous), *color));
	}

	out
}

/// 色のない中間点を、間の色の並びに置き換える。
fn with_hints(stops: Vec<(f32, Option<Color>)>) -> Vec<(f32, Color)> {
	let mut out: Vec<(f32, Color)> = Vec::with_capacity(stops.len());

	for (index, (at, color)) in stops.iter().enumerate() {
		if let Some(color) = color {
			out.push((*at, *color));
			continue;
		}

		let (Some(&(start, from)), Some(&(end, Some(to)))) = (out.last(), stops.get(index + 1))
		else {
			continue;
		};
		let middle = (at - start) / (end - start);

		// 端にある中間点では、そこで色が切り替わる。
		if end <= start || middle <= 0.0 {
			out.push((start, to));
		} else if middle >= 1.0 {
			out.push((end, from));
		} else {
			let power = 0.5_f32.ln() / middle.ln();

			out.extend((1..HINT_STEPS).map(|step| {
				let t = f32::from(step) / f32::from(HINT_STEPS);

				(
					start + (end - start) * t,
					mix_color(from, to, t.powf(power)),
				)
			}));
		}
	}

	out
}

/// 色の並びを、0から `end` までを覆うように繰り返す。
fn repeated(stops: &[(f32, Color)], end: f32) -> Vec<(f32, Color)> {
	let (first, last) = (stops[0].0, stops[stops.len() - 1].0);
	let period = last - first;

	// 幅のない並びは、最後の色だけになる。
	if period <= 0.0 || (end / period) > MAX_REPEATS as f32 {
		let color = stops[stops.len() - 1].1;

		return vec![(0.0, color), (end, color)];
	}

	let mut shift = (-first / period).floor() * period;
	let mut out = Vec::new();

	while first + shift < end {
		out.extend(stops.iter().map(|(at, color)| (at + shift, *color)));
		shift += period;
	}

	out
}

/// 見えない範囲の色を除き、範囲の端に、そこでの色を置く。
///
/// ホストの描画は0から1の位置だけを扱う。円形では1より外側も見えるので、描くときに円を広げる。
fn visible_stops(stops: Vec<(f32, Color)>, radial: bool) -> Vec<(f32, Color)> {
	let end = if radial { f32::INFINITY } else { 1.0 };
	let is_visible = |at: f32| (0.0..=end).contains(&at);

	if stops.iter().all(|(at, _)| is_visible(*at)) {
		return stops;
	}

	let first = stops[0];
	let last = stops[stops.len() - 1];
	let color_at = |edge: f32| {
		let pair = stops
			.windows(2)
			.find(|pair| (pair[0].0..pair[1].0).contains(&edge));

		match pair {
			Some([(start, from), (stop, to)]) => {
				mix_color(*from, *to, (edge - start) / (stop - start))
			}
			_ if edge < first.0 => first.1,
			_ => last.1,
		}
	};
	let mut out = Vec::new();

	if first.0 < 0.0 {
		out.push((0.0, color_at(0.0)));
	}

	out.extend(stops.iter().copied().filter(|(at, _)| is_visible(*at)));

	if last.0 > end || out.len() < 2 {
		out.push((1.0, color_at(1.0)));
	}

	out
}
