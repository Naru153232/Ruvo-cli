//! `mask` と `mask-*`。画像の並べ方は背景と同じなので、`background-*` の読み取りをそのまま使う。

use std::rc::Rc;

use ruvo_platform::Color;

use super::apply::{Context, keyword};
use super::background::{Backgrounds, BoxArea, Layer, background};
use super::style::{PaintStyle, Style};
use super::token::Tok;

/// マスクの値。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Masks {
	/// 画像と並べ方。すべて初期値なら `None`。
	pub images: Option<Rc<Backgrounds>>,
	/// 明るさをマスクに使うか。偽なら不透明度を使う。足りない分は前から繰り返す。
	luminance: Vec<bool>,
	/// 奥のマスクとの重なる部分だけを残すか。偽なら足し合わせる。
	intersects: Vec<bool>,
}

/// マスクの画像1枚の、そろった指定。
pub struct MaskLayer<'a> {
	pub layer: Layer<'a>,
	pub luminance: bool,
	pub intersects: bool,
}

const MODES: &[(&str, bool)] = &[
	// 画像とグラデーションでは、`match-source` は `alpha` と同じになる。
	("match-source", false),
	("alpha", false),
	("luminance", true),
];
const COMPOSITES: &[(&str, bool)] = &[("add", false), ("intersect", true)];
/// 範囲の名前。1つも書いていない `mask` では、`border-box` になる。
const AREAS: [&str; 3] = ["border-box", "padding-box", "content-box"];

impl Masks {
	/// 描く画像があるかを返す。
	pub fn is_shown(&self) -> bool {
		self.images.as_ref().is_some_and(|value| value.has_images())
	}

	/// 画像を、奥にあるものから順に返す。
	pub fn layers(&self) -> impl Iterator<Item = MaskLayer<'_>> {
		let cycled = |list: &[bool], index: usize| {
			list.get(index % list.len().max(1))
				.copied()
				.unwrap_or(false)
		};

		self.images.iter().flat_map(move |images| {
			let count = images.images.len();

			images.layers().enumerate().map(move |(at, layer)| {
				let index = count - 1 - at;
				let origin = match images.origins.is_empty() {
					true => BoxArea::Border,
					false => layer.origin,
				};

				MaskLayer {
					layer: Layer {
						origin,
						is_mask: true,
						..layer
					},
					luminance: cycled(&self.luminance, index),
					intersects: cycled(&self.intersects, index),
				}
			})
		})
	}
}

/// 名前から `-webkit-` を除いた、`mask` の後の部分を返す。`mask` の仲間でなければ `None`。
fn mask_part(name: &str) -> Option<&str> {
	let part = name.strip_prefix("-webkit-").unwrap_or(name);
	let part = part.strip_prefix("mask")?;

	matches!(
		part,
		"" | "-image"
			| "-position"
			| "-position-x"
			| "-position-y"
			| "-size"
			| "-repeat"
			| "-origin"
			| "-clip"
			| "-mode"
			| "-composite"
	)
	.then_some(part)
}

/// このファイルが扱うプロパティかを返す。
pub(super) fn is_mask(name: &str) -> bool {
	mask_part(name).is_some()
}

/// `,` で区切った語の一覧を読む。
fn flags(value: &[Tok], table: &[(&str, bool)]) -> Option<Vec<bool>> {
	value
		.split(|token| *token == Tok::Comma)
		.map(|part| keyword(part, table))
		.collect()
}

/// マスクのプロパティを反映する。知らない名前なら `None`。
pub(super) fn mask(
	style: &mut Style,
	name: &str,
	value: &[Tok],
	cx: &Context<'_>,
) -> Option<Option<()>> {
	let part = mask_part(name)?;

	Some(match part {
		"" => shorthand(style, value, cx),
		"-mode" => {
			flags(value, MODES).map(|list| edit(&mut style.paint, |mask| mask.luminance = list))
		}
		"-composite" => flags(value, COMPOSITES)
			.map(|list| edit(&mut style.paint, |mask| mask.intersects = list)),
		part => images(style, &format!("background{part}"), value, cx)
			.map(|list| edit(&mut style.paint, |mask| mask.images = list)),
	})
}

/// `mask` の省略形を読む。マスクにだけある語を除いた残りは、背景の省略形と同じ書き方になる。
fn shorthand(style: &mut Style, value: &[Tok], cx: &Context<'_>) -> Option<()> {
	let mut rest = Vec::with_capacity(value.len());
	let (mut luminance, mut intersects) = (Vec::new(), Vec::new());

	for (index, part) in value.split(|token| *token == Tok::Comma).enumerate() {
		let (mut mode, mut composite, mut has_area) = (None, None, false);

		if part.is_empty() {
			return None;
		}

		if index > 0 {
			rest.push(Tok::Comma);
		}

		for token in part {
			let one = std::slice::from_ref(token);

			if let Some(value) = keyword(one, MODES) {
				if mode.replace(value).is_some() {
					return None;
				}
			} else if let Some(value) = keyword(one, COMPOSITES) {
				if composite.replace(value).is_some() {
					return None;
				}
			} else {
				has_area |= AREAS.iter().any(|name| token.is(name));
				rest.push(token.clone());
			}
		}

		if !has_area {
			rest.push(Tok::Ident("border-box".into()));
		}

		luminance.push(mode.unwrap_or(false));
		intersects.push(composite.unwrap_or(false));
	}

	let list = images(style, "background", &rest, cx)?;

	// 画像がなければ初期値と同じなので、何も持たない。
	style.paint.mask = list.filter(|list| list.has_images()).map(|list| {
		Rc::new(Masks {
			images: Some(list),
			luminance,
			intersects,
		})
	});
	Some(())
}

/// マスクの画像を背景とみなして、背景のプロパティ `name` を反映した結果を返す。
fn images(
	style: &mut Style,
	name: &str,
	value: &[Tok],
	cx: &Context<'_>,
) -> Option<Option<Rc<Backgrounds>>> {
	let old = style
		.paint
		.mask
		.as_ref()
		.and_then(|mask| mask.images.clone());
	let own = std::mem::replace(&mut style.paint.backgrounds, old);
	let fill = (style.paint.background, style.paint.wide_background);

	style.paint.background = Color::TRANSPARENT;

	let done = background(style, name, value, cx).flatten();
	let has_color = !style.paint.background.is_transparent();
	let list = std::mem::replace(&mut style.paint.backgrounds, own);

	(style.paint.background, style.paint.wide_background) = fill;
	done?;

	// 背景にだけ書ける値は使えない。
	let is_invalid = has_color
		|| list
			.as_ref()
			.is_some_and(|list| list.clips.contains(&BoxArea::Text));

	(!is_invalid).then_some(list)
}

/// マスクの値を書き換える。すべて初期値に戻れば、持たない状態にする。
fn edit(paint: &mut PaintStyle, change: impl FnOnce(&mut Masks)) {
	let mut value = paint.mask.take().unwrap_or_default();

	change(Rc::make_mut(&mut value));
	paint.mask = (*value != Masks::default()).then_some(value);
}

/// マスクの値を `from` から写す。`copy` は背景のプロパティを写す関数。
pub(super) fn copy_mask(
	paint: &mut PaintStyle,
	name: &str,
	from: &PaintStyle,
	copy: impl FnOnce(&mut PaintStyle, &str, &PaintStyle) -> bool,
) -> bool {
	let Some(part) = mask_part(name) else {
		return false;
	};
	let source = from.mask.as_deref().cloned().unwrap_or_default();

	match part {
		"" => paint.mask = from.mask.clone(),
		"-mode" => edit(paint, |mask| mask.luminance = source.luminance),
		"-composite" => edit(paint, |mask| mask.intersects = source.intersects),
		part => {
			let of = |images: Option<Rc<Backgrounds>>| PaintStyle {
				backgrounds: images,
				..PaintStyle::default()
			};
			let mut to = of(paint.mask.as_ref().and_then(|mask| mask.images.clone()));

			if !copy(&mut to, &format!("background{part}"), &of(source.images)) {
				return false;
			}

			edit(paint, |mask| mask.images = to.backgrounds);
		}
	}

	true
}
