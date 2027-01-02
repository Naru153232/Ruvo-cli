//! `inherit`、`initial`、`unset` のために、1つのプロパティの値を別のスタイルから写す。

use super::apply::{Applied, side};
use super::apply_box::edges;
use super::apply_grid::grid;
use super::grid::GridStyle;
use super::style::{LayoutStyle, Motion, PaintStyle, Style};

/// 名前の一致する値を、すべて `$from` から写す。どれにも当たらなければ `false` になる。
macro_rules! copy {
	($to:expr, $from:expr, $name:expr, { $($($key:literal)|+ => $($($field:ident).+),+;)+ }) => {
		match $name {
			$($($key)|+ => {
				$($to.$($field).+ = $from.$($field).+.clone();)+
				true
			})+
			_ => false,
		}
	};
}

/// `name` の値を `from` から写す。省略形なら、含まれる値をすべて写す。
pub fn copy_property(style: &mut Style, name: &str, from: &Style) -> Applied {
	if name == "all" {
		copy_all(style, from);
		return Applied::Yes;
	}

	// `accent-color` は変数で持つので、写す値はない。
	if name == "accent-color" {
		return Applied::Yes;
	}

	let rtl = style.text.rtl;
	let found = text(style, name, from)
		|| layout(&mut style.layout, name, &from.layout)
		|| spacing(&mut style.layout, rtl, name, &from.layout)
		|| tracks(&mut style.layout, name, &from.layout)
		|| border(style, name, from)
		|| paint(&mut style.paint, name, &from.paint)
		|| motion(&mut style.motion, name, &from.motion);

	if name.starts_with("outline") {
		style.update_outline();
	}

	if name.starts_with("text-decoration") || name == "text-underline-offset" {
		style.update_decorations();
	}

	if found {
		Applied::Yes
	} else {
		Applied::UnknownProperty
	}
}

/// 書く向き、変数、OSの設定を除く、すべての値を写す。
fn copy_all(style: &mut Style, from: &Style) {
	let own = std::mem::replace(style, from.clone());

	style.text.rtl = own.text.rtl;
	style.text.vars = own.text.vars;
	style.text.scale = own.text.scale;
	// 受け継いだ線は、親の値に関係なく残る。
	style.text.font.decorations = own.text.font.decorations;
	style.paint.text_line.inherited = own.paint.text_line.inherited;
	style.update_outline();
	style.update_decorations();
}

/// 文字と、子に継承する値。
fn text(style: &mut Style, name: &str, from: &Style) -> bool {
	if name == "line-height" {
		let factor = from.text.line_height_factor;
		let size = style.text.font.size;

		// 単位のない値は、この要素の文字の大きさに掛け直す。
		style.text.line_height_factor = factor;
		style.text.font.line_height = match factor {
			Some(factor) => Some(factor * size),
			None => from.text.font.line_height,
		};

		return true;
	}

	if name == "user-select" {
		style.text.select = from.text.select;
		style.paint.contains_selection = from.paint.contains_selection;
		return true;
	}

	copy!(style.text, from.text, name, {
		"color" => font.color, wide_color;
		"font-family" => font.family;
		"font-size" => font.size;
		"font-weight" => font.weight;
		"font-style" => font.italic;
		"font-variant-numeric" => font.tabular_nums;
		"letter-spacing" => font.letter_spacing;
		"text-underline-offset" => underline_offset;
		"text-align" => align;
		"direction" => rtl;
		"white-space" => white_space;
		"tab-size" => tab_size;
		"text-shadow" => shadows;
		"text-transform" => transform;
		"cursor" => cursor;
		"visibility" => hidden;
		"pointer-events" => no_pointer;
		"-ruvo-max-font-scale" => max_scale;
		"-ruvo-selection-color" => selection_color;
		"caret-color" => caret_color;
		"-ruvo-placeholder-color" => placeholder_color;
		"scrollbar-color" => scrollbar_color;
	})
}

/// 大きさと並べ方。
fn layout(layout: &mut LayoutStyle, name: &str, from: &LayoutStyle) -> bool {
	copy!(layout, from, name, {
		"display" => display, outer, flow_root;
		"float" => float;
		"clear" => clear;
		"width" => width;
		"height" => height;
		"min-width" => min_width;
		"min-height" => min_height;
		"max-width" => max_width;
		"max-height" => max_height;
		"aspect-ratio" => aspect_ratio;
		"box-sizing" => border_box;
		"gap" => row_gap, column_gap, own_row_gap, own_column_gap;
		"row-gap" => row_gap, own_row_gap;
		"column-gap" => column_gap, own_column_gap;
		"flex-direction" => direction;
		"flex-wrap" => wrap;
		"flex-flow" => direction, wrap;
		"justify-content" => justify_content;
		"align-content" => align_content;
		"place-content" => align_content, justify_content;
		"align-items" => align_items;
		"justify-items" => justify_items;
		"place-items" => align_items, justify_items;
		"align-self" => align_self;
		"vertical-align" => vertical_align;
		"justify-self" => justify_self;
		"place-self" => align_self, justify_self;
		"order" => order;
		"flex" => grow, shrink, basis, basis_percent;
		"flex-grow" => grow;
		"flex-shrink" => shrink;
		"flex-basis" => basis, basis_percent;
		"grid-column" => grid_column;
		"grid-row" => grid_row;
		"grid-area" => grid_column, grid_row;
		"position" => position;
		"overflow" => overflow_x, overflow_y;
		"overflow-x" => overflow_x;
		"overflow-y" => overflow_y;
		"overscroll-behavior" => overscroll_x, overscroll_y;
		"overscroll-behavior-x" => overscroll_x;
		"overscroll-behavior-y" => overscroll_y;
		"container" => container, container_name;
		"container-type" => container;
		"container-name" => container_name;
	})
}

/// 辺ごとの余白と位置。
fn spacing(layout: &mut LayoutStyle, rtl: bool, name: &str, from: &LayoutStyle) -> bool {
	const ALL: &[usize] = &[0, 1, 2, 3];
	let (kind, sides) = match (side(name), name.split_once('-')) {
		(Some(side), _) => ("inset", &ALL[side..=side]),
		(None, Some((kind, part))) => match edges(part, rtl) {
			Some(sides) => (kind, sides),
			None => return false,
		},
		(None, None) => (name, ALL),
	};

	for side in sides {
		match kind {
			"margin" => layout.margin[*side] = from.margin[*side],
			"padding" => layout.padding[*side] = from.padding[*side],
			"inset" => layout.inset[*side] = from.inset[*side],
			_ => return false,
		}
	}

	true
}

/// Gridの列、行、線。
fn tracks(layout: &mut LayoutStyle, name: &str, from: &LayoutStyle) -> bool {
	if !name.starts_with("grid") {
		return false;
	}

	match name {
		"grid-column-start" => layout.grid_column[0] = from.grid_column[0].clone(),
		"grid-column-end" => layout.grid_column[1] = from.grid_column[1].clone(),
		"grid-row-start" => layout.grid_row[0] = from.grid_row[0].clone(),
		"grid-row-end" => layout.grid_row[1] = from.grid_row[1].clone(),
		"grid" => layout.grid = from.grid.clone(),
		_ => {
			let initial = GridStyle::default();
			let from = from.grid.as_deref().unwrap_or(&initial);

			return copy!(grid(layout), from, name, {
				"grid-template" => columns, rows, areas;
				"grid-template-columns" => columns;
				"grid-template-rows" => rows;
				"grid-template-areas" => areas;
				"grid-auto-columns" => auto_columns;
				"grid-auto-rows" => auto_rows;
				"grid-auto-flow" => column_flow, dense;
			});
		}
	}

	true
}

/// 枠線と角丸。
fn border(style: &mut Style, name: &str, from: &Style) -> bool {
	let Some(part) = name.strip_prefix("border") else {
		return false;
	};
	let part = part.strip_prefix('-').unwrap_or(part);

	if part == "radius" {
		style.paint.radius = from.paint.radius;
		return true;
	}

	if let Some(corner) = part.strip_suffix("-radius") {
		let corner = super::apply_paint::CORNERS
			.iter()
			.position(|name| *name == corner);

		return corner
			.map(|corner| style.paint.radius[corner] = from.paint.radius[corner])
			.is_some();
	}

	let Some((sides, kind)) = super::apply_paint::border_part(part) else {
		return false;
	};

	if !matches!(kind, "" | "width" | "style" | "color") {
		return false;
	}

	for side in sides {
		let line = from.layout.border_line[side];

		if matches!(kind, "" | "width") {
			style.layout.set_border(side, |to| to.width = line.width);
		}

		if matches!(kind, "" | "style") {
			(style.layout).set_border(side, |to| {
				(to.visible, to.kind) = (line.visible, line.kind);
			});
		}

		if matches!(kind, "" | "color") {
			style.paint.border_color[side] = from.paint.border_color[side];
			style.paint.wide_border[side] = from.paint.wide_border[side];
		}
	}

	true
}

/// 背景の画像の値。
fn background(paint: &mut PaintStyle, name: &str, from: &PaintStyle) -> bool {
	let from = from.backgrounds.as_deref().cloned().unwrap_or_default();
	let mut found = true;

	paint.edit_backgrounds(|to| {
		found = copy!(to, from, name, {
			"background-image" => images;
			"background-position" => positions;
			"background-size" => sizes;
			"background-repeat" => repeats;
			"background-origin" => origins;
			"background-clip" => clips;
			"background-attachment" => attachments;
		});

		if let Some(axis) = name.strip_prefix("background-position-") {
			let axis = usize::from(axis == "y");
			let position = from.positions.first().copied().unwrap_or_default();

			to.positions
				.iter_mut()
				.for_each(|both| both[axis] = position[axis]);
			found = true;
		}
	});

	found
}

/// 見た目だけの値。
fn paint(paint: &mut PaintStyle, name: &str, from: &PaintStyle) -> bool {
	let name = match name {
		"-webkit-background-clip" => "background-clip",
		name => name,
	};

	if name.starts_with("background-") && name != "background-color" {
		return background(paint, name, from);
	}

	if super::mask::is_mask(name) {
		return super::mask::copy_mask(paint, name, from, background);
	}

	copy!(paint, from, name, {
		"background" => background, wide_background, backgrounds;
		"background-color" => background, wide_background;
		"clip-path" | "-webkit-clip-path" => clip_path;
		"filter" => filter;
		"backdrop-filter" | "-webkit-backdrop-filter" => backdrop_filter;
		"box-shadow" => shadows;
		"text-decoration" => text_line.places, text_line.shape, text_line.color, text_line.thickness;
		"text-decoration-line" => text_line.places;
		"text-decoration-style" => text_line.shape;
		"text-decoration-color" => text_line.color;
		"text-decoration-thickness" => text_line.thickness;
		"outline" => outline_line, outline_color;
		"outline-width" => outline_line.width;
		"outline-style" => outline_line.visible, outline_line.kind;
		"outline-color" => outline_color;
		"outline-offset" => outline_offset;
		"opacity" => opacity;
		"transform" => transform;
		"translate" => translate;
		"rotate" => rotate;
		"scale" => scale;
		"transform-origin" => origin, origin_depth;
		"transform-style" => keeps_depth;
		"perspective" => perspective;
		"perspective-origin" => perspective_origin;
		"backface-visibility" | "-webkit-backface-visibility" => hides_back;
		"z-index" => z_index;
		"-ruvo-top-layer" => top_layer;
		"-ruvo-backdrop" => page_fill;
		"text-overflow" => ellipsis;
		"line-clamp" | "-webkit-line-clamp" => line_clamp;
		"object-fit" => object_fit;
		"tint-color" => tint_color;
	})
}

/// `transition` と `animation`。
fn motion(motion: &mut Motion, name: &str, from: &Motion) -> bool {
	if !name.starts_with("transition") && !name.starts_with("animation") {
		return false;
	}

	let from = from.lists();

	copy!(motion.lists_mut(), from, name, {
		"transition" => transition;
		"transition-property" => transition.property;
		"transition-duration" => transition.timing.duration;
		"transition-delay" => transition.timing.delay;
		"transition-timing-function" => transition.timing.easing;
		"animation" => animation;
		"animation-name" => animation.name;
		"animation-duration" => animation.timing.duration;
		"animation-delay" => animation.timing.delay;
		"animation-timing-function" => animation.timing.easing;
		"animation-iteration-count" => animation.iterations;
		"animation-direction" => animation.direction;
		"animation-fill-mode" => animation.fill;
		"animation-play-state" => animation.paused;
	})
}
