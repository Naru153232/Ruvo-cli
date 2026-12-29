//! 描画命令を Canvas 2D に渡す [`Renderer`] と、文字の計測。

use ruvo_platform::msg;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ruvo_platform::{
	Brush, Color, Command, FillRule, Filter, LineCap, LineJoin, PathSegment, Projection, Rect,
	RenderError, Renderer, RoundedRect, Scene, Stroke, TextRun, Transform, VectorPath,
};

use super::ffi::{self, Shape};
use crate::text::{FontFile, FontKey, FontMetrics, Measure, css_string};

/// 不透明度の違う2色の間を分ける数。
const FADE_STEPS: u8 = 16;

/// ブラウザ側に登録したフォントの番号。計測と描画で共有する。
#[derive(Clone, Default)]
pub struct FontTable(Rc<RefCell<Fonts>>);

#[derive(Default)]
struct Fonts {
	ids: HashMap<FontKey, u32>,
	/// 登録番号とその書体名。
	families: Vec<(u32, String)>,
	/// アプリが加えた書体の名前。CSS の `font-family` の形で、コンマで始まる。
	fallback: String,
}

impl Fonts {
	/// 消した書体を候補からも外し、古い CSS 文字列の番号を両側で手放す。
	fn refresh(&mut self) {
		let mut fallback = String::new();
		let mut seen = HashSet::new();

		for (_, name) in &self.families {
			if seen.insert(name) {
				fallback.push_str(name);
			}
		}

		if self.fallback != fallback {
			self.fallback = fallback;
			self.ids.clear();
			ffi::font_reset();
		}
	}
}

impl FontTable {
	/// 番号を返す。初めてのフォントは登録する。
	fn id(&self, font: &FontKey) -> u32 {
		if let Some(id) = self.0.borrow().ids.get(font) {
			return *id;
		}

		let mut fonts = self.0.borrow_mut();
		// 指定した書体にない文字は、OS のフォントより先にアプリの書体で探す。
		let id = ffi::font_register(&format!("{}{}", font.to_css(), fonts.fallback));

		fonts.ids.insert(font.clone(), id);
		id
	}
}

impl Measure for FontTable {
	/// `measureText` で測る。
	fn width(&self, font: &FontKey, letter_spacing: f32, text: &str) -> f32 {
		ffi::font_width(self.id(font), letter_spacing, text)
	}

	/// フォントが持つ高さを読む。
	fn metrics(&self, font: &FontKey) -> FontMetrics {
		let (ascent, descent) = ffi::font_metrics(self.id(font));

		FontMetrics { ascent, descent }
	}

	/// すべての別名で登録する。
	fn add_font(&self, file: &FontFile, bytes: &[u8]) -> Result<(), String> {
		self.add_font_for(0, file, bytes)
	}

	/// すべての別名を同じ素材の番号に関連付ける。
	fn add_font_for(&self, key: u32, file: &FontFile, bytes: &[u8]) -> Result<(), String> {
		for family in &file.families {
			if !ffi::font_add(key, family, &file.weight, file.italic, bytes) {
				return Err(msg!("font.browser").to_owned());
			}
		}

		let mut fonts = self.0.borrow_mut();
		// 別名はどれも同じ書体なので、候補には1つだけ加える。
		let entry = (key, format!(", {}", css_string(&file.families[0])));

		if !fonts.families.contains(&entry) {
			fonts.families.push(entry);
			fonts.refresh();
		}

		Ok(())
	}

	/// 削除された素材の書体と、ほかの素材が使っていない代替候補を取り除く。
	fn release_fonts(&self, keys: &[u32]) {
		for key in keys {
			ffi::font_release(*key);
		}

		let mut fonts = self.0.borrow_mut();

		fonts.families.retain(|(key, _)| !keys.contains(key));
		fonts.refresh();
	}
}

pub struct CanvasRenderer {
	fonts: FontTable,
}

impl CanvasRenderer {
	/// 計測と同じフォントの一覧を使って作る。
	pub fn new(fonts: FontTable) -> Self {
		Self { fonts }
	}

	/// 命令を1つ描く。
	fn draw(&self, command: &Command) {
		match command {
			Command::Fill { shape, brush } => draw_fill(shape, brush),
			Command::Ring {
				outer,
				inner,
				color,
			} => ffi::draw_ring(&flatten(outer), &flatten(inner), pack(*color)),
			Command::Quad { points, color } => {
				let [a, b, c, d] = points;
				let points = [a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y];

				ffi::draw_quad(&points, pack(*color));
			}
			Command::Path { path, rule, brush } => {
				choose_brush(brush);
				ffi::draw_path(&encode_path(path), *rule == FillRule::EvenOdd);
			}
			Command::Stroke {
				path,
				stroke,
				brush,
			} => {
				choose_brush(brush);
				ffi::draw_stroke(&encode_path(path), &encode_stroke(stroke), &stroke.dash);
			}
			Command::Shadow {
				shape,
				blur,
				color,
				cutout,
			} => {
				let cutout = cutout.as_ref().map(flatten);

				ffi::draw_shadow(&flatten(shape), *blur, pack(*color), cutout.as_ref());
			}
			// 字形を直接描く方法が Canvas にはなく、Web の文字の配置もこの命令を作らない。
			Command::Glyphs(_) => {}
			Command::Text(run) => self.draw_text(run),
			Command::Image { id, rect, clip } => {
				let rect = [rect.x, rect.y, rect.width, rect.height];

				ffi::draw_image(*id, &rect, &flatten(clip));
			}
			Command::PushClip(shape) => ffi::draw_push_clip(&flatten(shape)),
			Command::PushTransform(transform) => ffi::draw_push_transform(&transform.0),
			Command::PopClip | Command::PopTransform => ffi::draw_pop(),
			// 描画面の大きさを決める [`Depth`] が呼ぶ。
			Command::PushProjection { .. } | Command::PopProjection => {}
			Command::PushOpacity(opacity) => ffi::draw_push_opacity(*opacity),
			Command::PopOpacity => ffi::draw_pop_opacity(),
			Command::PushFilter(filters) => ffi::draw_push_filter(&encode_filters(filters)),
			Command::PopFilter => ffi::draw_pop_filter(),
			Command::Backdrop { shape, filters } => {
				ffi::draw_push_clip(&flatten(shape));
				ffi::draw_backdrop(&encode_filters(filters));
				ffi::draw_pop();
			}
		}
	}

	/// 文字を描く。飾り線は、別の命令になっている。
	fn draw_text(&self, run: &TextRun) {
		let style = &run.style;
		let color = pack(style.color);
		let font = self.fonts.id(&FontKey::new(style));
		let (x, y) = (run.origin.x, run.origin.y);

		ffi::draw_text(font, &run.text, x, y, color, style.letter_spacing);
	}
}

impl Renderer for CanvasRenderer {
	/// 描画面の大きさを変える。中身は消える。
	fn resize(&mut self, width: u32, height: u32) {
		ffi::draw_resize(width, height);
	}

	/// 命令を順に描く。Canvas 2D は失敗を返さず、失われた描画面には何も描かない。
	fn render(&mut self, scene: &Scene) -> Result<(), RenderError> {
		ffi::draw_begin(scene.scale, pack(scene.background));

		let mut depth = Depth::new(scene);

		for command in &scene.commands {
			if depth.follow(command) {
				self.draw(command);
			}
		}

		Ok(())
	}

	/// ブラウザ側のキャッシュを捨てる。
	fn trim(&mut self) {
		ffi::draw_trim();
	}
}

/// 効果が描画面の外の中身を読む長さの上限。`canvas-renderer.js` の値と同じ。
const MAX_MARGIN: f32 = 512.0;

/// 描いている面の変形と範囲。
struct Surface {
	transforms: Vec<Projection>,
	/// 見える画素の範囲。
	screen: Rect,
}

/// 奥行きのある平面を描く面を、入れ子の順に覚える。
struct Depth {
	surfaces: Vec<Surface>,
	/// 見えない平面の中にいるときの、平面の入れ子の数。
	skipped: usize,
}

impl Depth {
	/// 画面全体を描く状態で始める。
	fn new(scene: &Scene) -> Self {
		let scale = scene.scale;
		let screen = Rect::new(
			-MAX_MARGIN,
			-MAX_MARGIN,
			scene.size.width * scale + MAX_MARGIN * 2.0,
			scene.size.height * scale + MAX_MARGIN * 2.0,
		);

		Self {
			surfaces: vec![Surface {
				transforms: vec![Transform::scale(scale, scale).into()],
				screen,
			}],
			skipped: 0,
		}
	}

	/// 命令の前後の変形を追い、平面の始まりと終わりを描画側へ伝える。命令を描くかを返す。
	fn follow(&mut self, command: &Command) -> bool {
		if self.skipped > 0 {
			match command {
				Command::PushProjection { .. } => self.skipped += 1,
				Command::PopProjection => self.skipped -= 1,
				_ => {}
			}

			return false;
		}

		let Some(surface) = self.surfaces.last_mut() else {
			return true;
		};
		let Some(transform) = surface.transforms.last().copied() else {
			return true;
		};

		match command {
			Command::PushTransform(inner) => {
				(surface.transforms).push(transform.then_inner(&(*inner).into()));
			}
			Command::PopTransform => {
				surface.transforms.pop();
			}
			Command::PushProjection { area, matrix } => {
				let whole = transform.then_inner(matrix);
				let sheet = (whole.sheet(*area, surface.screen))
					.and_then(|sheet| Some((sheet, sheet.place.invert()?)));
				let Some((sheet, back)) = sheet else {
					self.skipped = 1;
					return false;
				};
				let [width, height] = sheet.size;

				// 今の描画面の変形は、描画側が覚えているものを掛ける。
				ffi::draw_push_projection(
					&matrix.then_inner(&back.into()).0,
					&sheet.place.0,
					width,
					height,
				);
				self.surfaces.push(Surface {
					transforms: vec![sheet.place.into()],
					screen: Rect::new(0.0, 0.0, width as f32, height as f32),
				});
			}
			Command::PopProjection => {
				self.surfaces.pop();
				ffi::draw_pop_projection();
			}
			_ => {}
		}

		true
	}
}

/// 図形を単色かグラデーションで塗る。
fn draw_fill(shape: &RoundedRect, brush: &Brush) {
	let shape = flatten(shape);

	match brush {
		Brush::Solid(color) => ffi::draw_fill(&shape, pack(*color)),
		Brush::Linear { .. } | Brush::Radial { .. } => {
			choose_brush(brush);
			ffi::draw_shape(&shape);
		}
	}
}

/// 続く図形の塗り方を選ぶ。
fn choose_brush(brush: &Brush) {
	let (is_radial, place, stops) = match brush {
		Brush::Solid(color) => return ffi::draw_brush_color(pack(*color)),
		Brush::Linear { from, to, stops } => (false, [from.x, from.y, to.x, to.y], stops),
		Brush::Radial {
			center,
			radii,
			stops,
		} => (true, [center.x, center.y, radii.width, radii.height], stops),
	};
	let (offsets, colors): (Vec<f32>, Vec<u32>) = fade_stops(stops)
		.into_iter()
		.map(|(offset, color)| (offset, pack(color)))
		.unzip();

	ffi::draw_brush_gradient(is_radial, &place, &offsets, &colors);
}

/// 不透明度の違う2色の間に、CSSと同じ混ぜ方の色を加える。
///
/// Canvas 2Dはアルファを乗算せずに混ぜるので、そのままでは透明な側の色が混ざる。
fn fade_stops(stops: &[(f32, Color)]) -> Vec<(f32, Color)> {
	let mut result = Vec::with_capacity(stops.len());

	for (index, &(offset, color)) in stops.iter().enumerate() {
		result.push((offset, color));

		let Some(&(next_offset, next)) = stops.get(index + 1) else {
			continue;
		};

		if color.a == next.a || next_offset <= offset {
			continue;
		}

		// 端の色も、相手の色をした透明にそろえるため、0と1の位置にも置く。
		for step in 0..=FADE_STEPS {
			let rate = f32::from(step) / f32::from(FADE_STEPS);

			result.push((
				offset + (next_offset - offset) * rate,
				mix(color, next, rate),
			));
		}
	}

	result
}

/// アルファを乗算した値で2色を混ぜる。
fn mix(from: Color, to: Color, rate: f32) -> Color {
	let alpha = from.a + (to.a - from.a) * rate;
	let part = |from_part: f32, to_part: f32| {
		(from_part * from.a * (1.0 - rate) + to_part * to.a * rate) / alpha
	};

	// 完全に透明な端では、隣の色を保つ。
	if alpha <= 0.0 {
		let visible = if from.a > to.a { from } else { to };

		return Color { a: 0.0, ..visible };
	}

	Color {
		r: part(from.r, to.r),
		g: part(from.g, to.g),
		b: part(from.b, to.b),
		a: alpha,
	}
}

/// パスを、種類の番号と座標の並びにする。番号は `canvas-renderer.js` の `addPath` と一致させる。
fn encode_path(path: &VectorPath) -> Vec<f32> {
	let mut values = Vec::with_capacity(path.0.len() * 4);

	for segment in &path.0 {
		match *segment {
			PathSegment::Move(to) => values.extend([0.0, to.x, to.y]),
			PathSegment::Line(to) => values.extend([1.0, to.x, to.y]),
			PathSegment::Quad(control, to) => {
				values.extend([2.0, control.x, control.y, to.x, to.y]);
			}
			PathSegment::Cubic(first, second, to) => {
				values.extend([3.0, first.x, first.y, second.x, second.y, to.x, to.y]);
			}
			PathSegment::Close => values.push(4.0),
		}
	}

	values
}

/// 線の引き方を数値の並びにする。番号は `canvas-renderer.js` の配列の順。
fn encode_stroke(stroke: &Stroke) -> [f32; 5] {
	let cap = match stroke.cap {
		LineCap::Butt => 0.0,
		LineCap::Round => 1.0,
		LineCap::Square => 2.0,
	};
	let join = match stroke.join {
		LineJoin::Miter => 0.0,
		LineJoin::Round => 1.0,
		LineJoin::Bevel => 2.0,
	};

	[
		stroke.width,
		stroke.miter_limit,
		stroke.dash_offset,
		cap,
		join,
	]
}

/// 角丸の四角形を数値の並びにする。
fn flatten(shape: &RoundedRect) -> Shape {
	let RoundedRect { rect, radii } = shape;
	let [a, b, c, d] = *radii;

	[
		rect.x,
		rect.y,
		rect.width,
		rect.height,
		a.width,
		a.height,
		b.width,
		b.height,
		c.width,
		c.height,
		d.width,
		d.height,
	]
}

/// 色を 0xRRGGBBAA に詰める。
fn pack(color: Color) -> u32 {
	u32::from_be_bytes(color.to_rgba8())
}

/// 効果を、種類の番号と値の並びにする。並びは `web/canvas-renderer.js` と合わせる。
fn encode_filters(filters: &[Filter]) -> Vec<f32> {
	let mut out = Vec::new();

	for filter in filters {
		match *filter {
			Filter::Blur(sigma) => out.extend([0.0, sigma]),
			Filter::DropShadow { x, y, blur, color } => {
				let [r, g, b, a] = pack(color).to_be_bytes().map(f32::from);

				out.extend([1.0, x, y, blur, r, g, b, a]);
			}
			Filter::Matrix(matrix) => {
				out.push(2.0);
				out.extend(matrix);
			}
		}
	}

	out
}
