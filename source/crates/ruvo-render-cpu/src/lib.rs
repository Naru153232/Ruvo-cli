//! 描画命令をCPUで画素にする。GPUやOSの描画機能を使わないので、どの環境でも同じ結果になる。
//!
//! 画素は、アルファを乗算済みのRGBA8を、左上から行の順に並べたもの。
//! [`CpuRenderer::set_partial`] で有効にすると、前の画素を残し、変わった部分だけを描き直す。

mod bounds;
mod damage;
mod filters;
mod images;
mod project;
mod shadow;
mod shapes;
mod workspace;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ruvo_platform::{
	Brush, Color, Command, FillRule, Filter, GlyphRun, ImageId, Projection, Rect, RoundedRect,
	Scene,
};
use vello_cpu::kurbo::{Affine, Diagonal2};
use vello_cpu::peniko::{Blob, Fill, FontData, ImageAlphaType, ImageSampler};
use vello_cpu::{
	Glyph, Image, ImageSource, PixelMetadata, Pixmap, PixmapMut, RasterizerSettings, RenderContext,
	Resources, TargetInit,
};

pub use bounds::Area;
pub use images::{DecodedImage, ImageBatch};

use bounds::{Fonts, cover};
use damage::{Mark, Side, Survey};
use shapes::{
	affine, brush_paint, clip_path, color, fit_image, path, quad_path, rect, shadow_path, stroke,
	vector_path,
};
use workspace::{Workspace, closing};

/// `vello_cpu` のぼかした四角形に渡す、標準偏差に対する倍率。
///
/// 辺の濃さを `erf(距離 / σ√2)` でなく `erf(距離 / σ)` で求めるので、渡す前に補う。
const SHADOW_SCALE: f32 = std::f32::consts::SQRT_2;
/// 1画素のバイト数。
const PIXEL: usize = 4;

/// 画面1枚分のバイト数を返す。
fn byte_count((width, height): (u16, u16)) -> usize {
	usize::from(width) * usize::from(height) * PIXEL
}

/// 描いた結果。次に描くまで使える。
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
	/// アルファを乗算済みのRGBA8。1行は `width * 4` バイト。
	pub pixels: &'a [u8],
	pub width: u32,
	pub height: u32,
}

/// 最後に描いた画面の画素がある場所。
enum Kept {
	/// 残っていない。
	Nowhere,
	/// [`CpuRenderer::draw`] の内部バッファ。
	Inside,
	/// ホストが [`CpuRenderer::keep`] で預けた領域。
	Host(Box<dyn AsRef<[u8]>>),
}

/// 最後に描いた画面。次の画面と比べる。
struct Shown {
	size: (u16, u16),
	background: Color,
	commands: Vec<Command>,
	marks: Vec<Mark>,
	pixels: Kept,
}

/// 描画の作業領域と、読み込んだ画像。
pub struct CpuRenderer {
	context: RenderContext,
	resources: Resources,
	target: Vec<u8>,
	images: HashMap<ImageId, Arc<Pixmap>>,
	fonts: Fonts,
	/// 変わった部分だけを描き直すか。
	partial: bool,
	/// 部分再描画が無効なら、常に `None`。
	shown: Option<Shown>,
	/// 最後に描いてから、中身が変わった画像。
	replaced: HashSet<ImageId>,
	redrawn: Vec<Area>,
}

impl Default for CpuRenderer {
	/// [`Self::new`] と同じ。
	fn default() -> Self {
		Self::new()
	}
}

impl CpuRenderer {
	/// 何も描いていない状態で始める。大きさは描くときに決まる。
	pub fn new() -> Self {
		Self {
			context: RenderContext::new(1, 1),
			resources: Resources::new(),
			target: Vec::new(),
			images: HashMap::new(),
			fonts: Fonts::default(),
			partial: false,
			shown: None,
			replaced: HashSet::new(),
			redrawn: Vec::new(),
		}
	}

	/// 変わった部分だけを描き直すかを決める。初期状態では無効で、毎回全体を描く。
	///
	/// 全体を描いた画素との一致を確かめ終えていないので、確かめるまでホストでは有効にしない。
	pub fn set_partial(&mut self, partial: bool) {
		self.partial = partial;
		self.shown = None;
	}

	/// 画像を使えるようにする。画素はアルファを乗算済みのRGBA8。大きさが合わなければ使わない。
	/// `Vec` を渡すと、写しを作らずにそのまま使う。
	/// 同じ画素の画像をすでに持っていれば、渡された画素を手放して、持っているものを共有する。
	pub fn set_image(
		&mut self,
		id: ImageId,
		width: u16,
		height: u16,
		pixels: impl Into<Vec<u8>>,
	) -> bool {
		let pixels = pixels.into();

		if pixels.len() != usize::from(width) * usize::from(height) * 4 {
			return false;
		}

		let pixmap = match self.same_image(width, height, &pixels) {
			Some(known) => known,
			None => {
				let metadata = PixelMetadata {
					may_have_transparency: (pixels.as_chunks::<4>().0.iter())
						.any(|pixel| pixel[3] < 255),
					alpha_type: ImageAlphaType::AlphaPremultiplied,
				};

				Arc::new(Pixmap::from_parts(pixels, width, height, metadata))
			}
		};

		self.images.insert(id, pixmap);
		self.replaced.insert(id);
		true
	}

	/// 同じ大きさで同じ画素の画像をすでに持っていれば、それを返す。
	///
	/// 一覧の行ごとに同じ画像を読み込んでも、画素は1枚分しか持たない。違う画像は、ほとんどが
	/// 最初の数画素で違うと分かるので、比べる時間は短い。
	fn same_image(&self, width: u16, height: u16, pixels: &[u8]) -> Option<Arc<Pixmap>> {
		let is_same = |known: &&Arc<Pixmap>| {
			known.width() == width && known.height() == height && known.data_as_u8_slice() == pixels
		};

		self.images.values().find(is_same).cloned()
	}

	/// 画像を手放す。
	pub fn remove_image(&mut self, id: ImageId) {
		self.images.remove(&id);
		self.replaced.insert(id);
	}

	/// 作り直せるキャッシュを捨てる。
	pub fn trim(&mut self) {
		self.resources = Resources::new();
		self.context = RenderContext::new(1, 1);
		self.fonts = Fonts::default();
		// 表示中の画像はホストが管理する。ここには前の画面の大きな領域を残さない。
		self.target = Vec::new();
		self.shown = None;
	}

	/// 論理寸法と倍率を画素数に変換する。面を準備するホストも同じ丸め方を使う。
	pub fn dimensions(scene: &Scene) -> (u16, u16) {
		let physical = |length: f32| ((length * scene.scale).round() as u16).max(1);

		(physical(scene.size.width), physical(scene.size.height))
	}

	/// ホストの所有する RGBA8 領域へ直接描く。大きさが合わなければ書き込まない。
	///
	/// [`Self::keep`] で預かった前の画素があれば、変わらない部分をそこから写す。
	pub fn draw_into(&mut self, scene: &Scene, pixels: &mut [u8]) -> bool {
		let size = Self::dimensions(scene);

		if pixels.len() != byte_count(size) {
			return false;
		}

		let survey = Survey::new(scene, size, &mut self.fonts, self.partial);
		let kept = match self.shown.as_mut().map(|shown| &mut shown.pixels) {
			Some(pixels @ Kept::Host(_)) => std::mem::replace(pixels, Kept::Nowhere),
			_ => Kept::Nowhere,
		};
		let whole = [Area::whole(size)];
		let areas = match kept {
			Kept::Host(previous) if (*previous).as_ref().len() == pixels.len() => {
				let areas = self.changes(scene, &survey, size);

				if areas != whole {
					pixels.copy_from_slice((*previous).as_ref());
				}

				areas
			}
			_ => whole.to_vec(),
		};

		self.render(scene, &survey, &areas, size, pixels);
		self.remember(scene, survey, areas, size, Kept::Nowhere);
		true
	}

	/// 直前の [`Self::draw_into`] で描いた画素を預かり、次の描画で変わらない部分に使う。
	///
	/// 部分再描画が無効なら、受け取らずに手放す。
	/// ホストは、預けた後に中身を変えてはならない。次に描くか [`Self::trim`] を呼ぶと手放す。
	pub fn keep(&mut self, pixels: Box<dyn AsRef<[u8]>>) {
		if let Some(shown) = &mut self.shown
			&& matches!(shown.pixels, Kept::Nowhere)
		{
			shown.pixels = Kept::Host(pixels);
		}
	}

	/// 再利用する内部バッファに描く。部分再描画が有効なら、変わった部分だけを描き直す。
	pub fn draw(&mut self, scene: &Scene) -> Frame<'_> {
		let size = Self::dimensions(scene);
		let survey = Survey::new(scene, size, &mut self.fonts, self.partial);
		let is_inside = |shown: &Shown| matches!(shown.pixels, Kept::Inside);
		let areas = match self.shown.as_ref().is_some_and(is_inside) {
			true => self.changes(scene, &survey, size),
			false => vec![Area::whole(size)],
		};

		// 途中で失敗しても、描きかけの画素を次の描画で使わないようにする。
		self.shown = None;

		// 描画中だけ取り出し、作業領域と同時に借りられるようにする。
		let mut pixels = std::mem::take(&mut self.target);

		if pixels.len() != byte_count(size) {
			// 古い領域を先に手放し、大きさの変更中に2枚分を持たない。
			drop(pixels);
			pixels = vec![0; byte_count(size)];
		}

		self.render(scene, &survey, &areas, size, &mut pixels);
		self.target = pixels;
		self.remember(scene, survey, areas, size, Kept::Inside);

		Frame {
			pixels: &self.target,
			width: size.0.into(),
			height: size.1.into(),
		}
	}

	/// 直前の描画で描き直した範囲を返す。同じ画面を続けて描いたときは空になる。
	pub fn redrawn(&self) -> &[Area] {
		&self.redrawn
	}

	/// 前の画面と比べて、描き直す範囲を返す。
	fn changes(&self, scene: &Scene, survey: &Survey, size: (u16, u16)) -> Vec<Area> {
		match &self.shown {
			// 効果は周りの画素を読むので、範囲を絞らずに全体を描く。
			_ if scene.commands.iter().any(reads_pixels) => vec![Area::whole(size)],
			Some(shown) if shown.size == size && shown.background == scene.background => {
				let old = Side {
					commands: &shown.commands,
					marks: &shown.marks,
				};
				let new = Side {
					commands: &scene.commands,
					marks: &survey.marks,
				};

				damage::compare(old, new, &self.replaced, size)
			}
			_ => vec![Area::whole(size)],
		}
	}

	/// 次の画面と比べるために、描いた内容を残す。
	fn remember(
		&mut self,
		scene: &Scene,
		survey: Survey,
		areas: Vec<Area>,
		size: (u16, u16),
		pixels: Kept,
	) {
		self.redrawn = areas;
		self.replaced.clear();

		if !self.partial {
			return;
		}

		self.shown = Some(Shown {
			size,
			background: scene.background,
			commands: scene.commands.clone(),
			marks: survey.marks,
			pixels,
		});
	}

	/// 指定した範囲を描く。範囲の外の画素には触れない。
	fn render(
		&mut self,
		scene: &Scene,
		survey: &Survey,
		areas: &[Area],
		size: (u16, u16),
		pixels: &mut [u8],
	) {
		let row = usize::from(size.0) * PIXEL;

		for area in areas {
			let rows = usize::from(area.top) * row..usize::from(area.bottom) * row;

			self.prepare(scene, survey, *area, size);

			if area.width() == size.0 {
				self.rasterize(scene, *area, &mut pixels[rows]);
				continue;
			}

			let part_row = usize::from(area.width()) * PIXEL;
			let left = usize::from(area.left) * PIXEL;
			let mut part = vec![0; area.pixels() * PIXEL];

			self.rasterize(scene, *area, &mut part);

			for (target, source) in pixels[rows]
				.chunks_exact_mut(row)
				.zip(part.chunks_exact(part_row))
			{
				target[left..left + part_row].copy_from_slice(source);
			}
		}
	}

	/// 範囲に触れる命令だけを実行し、出力先に転送する準備を整える。
	///
	/// 座標は画面全体を描くときと同じにする。位置をずらすと、丸めの違いで画素が変わる。
	/// 範囲は、色を順に計算する命令の左右の端を含む。[`damage::compare`] が決める。
	fn prepare(&mut self, scene: &Scene, survey: &Survey, area: Area, size: (u16, u16)) {
		if (self.context.width(), self.context.height()) != size {
			self.context = RenderContext::new(size.0, size.1);
		}

		self.context.reset();

		let base = Affine::scale(scene.scale.into());
		let mut transforms = vec![base];
		let places = Places {
			areas: &survey.areas,
			drawn: area,
		};

		self.context.set_transform(base);
		self.run(
			&scene.commands,
			Some(places),
			Area::whole(size),
			scene.background,
			&mut transforms,
		);
		self.context.flush();
	}

	/// 命令を順に描く。効果をかけるまとまりと、背後への効果は、別の作業領域で描いてから重ねる。
	///
	/// `places` があれば、描く範囲に触れる命令だけを描く。`limit` は画素を読む範囲の上限で、
	/// `background` は背後への効果が読む、何も描いていない画素の色。
	/// 閉じていない `Push*` を閉じる命令を、閉じる順に返す。
	fn run(
		&mut self,
		commands: &[Command],
		places: Option<Places>,
		limit: Area,
		background: Color,
		transforms: &mut Vec<Affine>,
	) -> Vec<Command> {
		let mut open = Vec::new();
		let mut index = 0;

		while index < commands.len() {
			let command = &commands[index];
			let touches = places.is_none_or(|places| places.areas[index].touches(&places.drawn));

			if !touches {
				index += 1;
				continue;
			}

			match command {
				Command::PushFilter(filters) => {
					let end = closing(commands, index);
					let region =
						places.map_or(limit, |places| places.areas[index].intersect(&limit));

					self.filtered(&commands[index + 1..end], filters, region, transforms);
					index = end + 1;
					continue;
				}
				Command::PushProjection { area, matrix } => {
					let end = closing(commands, index);
					let region =
						places.map_or(limit, |places| places.areas[index].intersect(&limit));

					self.projected(&commands[index + 1..end], *area, matrix, region, transforms);
					index = end + 1;
					continue;
				}
				Command::Backdrop { shape, filters } => {
					self.backdrop(
						&commands[..index],
						*shape,
						filters,
						limit,
						background,
						transforms,
					);
				}
				Command::PushClip(_) => open.push(Command::PopClip),
				Command::PushOpacity(_) => open.push(Command::PopOpacity),
				Command::PopClip | Command::PopOpacity => {
					open.pop();
				}
				_ => {}
			}

			self.command(command, transforms);
			index += 1;
		}

		open.reverse();
		open
	}

	/// まとまりの中身を透明な作業領域に描き、効果を順にかけてから、`limit` の中に重ねる。
	fn filtered(
		&mut self,
		commands: &[Command],
		filters: &[Filter],
		limit: Area,
		transforms: &[Affine],
	) {
		let transform = transforms.last().copied().unwrap_or_default();
		let transparent = Color {
			r: 0.0,
			g: 0.0,
			b: 0.0,
			a: 0.0,
		};

		let Some(space) = Workspace::new(commands, filters, transform, limit, &mut self.fonts)
		else {
			return;
		};
		let region = space.source;
		let mut pixels = self.offscreen(commands, space.transform, space.size, region, transparent);

		for filter in filters {
			crate::filters::apply(
				&mut pixels,
				region.width(),
				region.height(),
				filter,
				transform,
			);
		}

		self.paste(space.cut(&pixels), space.shown, None, transform);
	}

	/// まとまりの中身を平らなまま別の作業領域に描き、奥行きのある平面として `limit` の中に重ねる。
	fn projected(
		&mut self,
		commands: &[Command],
		area: Rect,
		matrix: &Projection,
		limit: Area,
		transforms: &[Affine],
	) {
		let transform = transforms.last().copied().unwrap_or_default();
		let matrix = project::placed(transform, matrix);
		let shown = project::touched(&matrix, area, limit);

		if shown.is_empty() {
			return;
		}

		let Some(sheet) = matrix.sheet(area, project::screen_of(shown)) else {
			return;
		};
		let size = sheet.size.map(|length| length as u16);
		let whole = Area::whole((size[0], size[1]));
		let place = affine(&sheet.place);
		let pixels = self.offscreen(
			commands,
			place,
			(size[0], size[1]),
			whole,
			Color::TRANSPARENT,
		);

		self.paste(
			project::project(&pixels, &sheet, shown),
			shown,
			None,
			transform,
		);
	}

	/// ここまでに描いた内容を読み、`shape` の中に効果をかけて描き直す。
	fn backdrop(
		&mut self,
		before: &[Command],
		shape: RoundedRect,
		filters: &[Filter],
		limit: Area,
		background: Color,
		transforms: &[Affine],
	) {
		let transform = transforms.last().copied().unwrap_or_default();
		let base = transforms.first().copied().unwrap_or_default();
		let reach = crate::filters::reach(filters, transform);
		let region = cover(rect(shape.rect), transform, 1.0 + reach, limit);

		if region.is_empty() || filters.is_empty() {
			return;
		}

		let size = (self.context.width(), self.context.height());
		let mut pixels = self.offscreen(before, base, size, region, background);

		for filter in filters {
			crate::filters::apply(
				&mut pixels,
				region.width(),
				region.height(),
				filter,
				transform,
			);
		}

		self.paste(pixels, region, Some(&shape), transform);
	}

	/// 命令を `size` の大きさの新しい作業領域に描き、`region` の画素を返す。
	///
	/// 今の作業領域と字形のキャッシュは、描き終えるまで脇へ置く。
	fn offscreen(
		&mut self,
		commands: &[Command],
		transform: Affine,
		size: (u16, u16),
		region: Area,
		background: Color,
	) -> Vec<u8> {
		let context = std::mem::replace(&mut self.context, RenderContext::new(size.0, size.1));
		let resources = std::mem::replace(&mut self.resources, Resources::new());
		let mut transforms = vec![transform];
		let mut pixels = vec![0; region.pixels() * PIXEL];

		self.context.set_transform(transform);

		let open = self.run(commands, None, region, background, &mut transforms);

		for pop in &open {
			self.command(pop, &mut transforms);
		}

		self.context.flush();

		if let Some(target) = PixmapMut::new(region.width(), region.height(), &mut pixels) {
			let settings = RasterizerSettings {
				target_init: TargetInit::Clear(color(background)),
				offset: (-i32::from(region.left), -i32::from(region.top)),
				..RasterizerSettings::default()
			};

			self.context
				.render_with(target, &mut self.resources, settings);
		}

		self.context = context;
		self.resources = resources;
		pixels
	}

	/// 画素を `region` の位置へ重ねる。`clip` があれば、その形の中だけに描く。
	fn paste(
		&mut self,
		pixels: Vec<u8>,
		region: Area,
		clip: Option<&RoundedRect>,
		transform: Affine,
	) {
		let metadata = PixelMetadata {
			may_have_transparency: true,
			alpha_type: ImageAlphaType::AlphaPremultiplied,
		};
		let pixmap = Pixmap::from_parts(pixels, region.width(), region.height(), metadata);
		let (left, top) = (f64::from(region.left), f64::from(region.top));
		let place = vello_cpu::kurbo::Rect::new(
			left,
			top,
			f64::from(region.right),
			f64::from(region.bottom),
		);
		let context = &mut self.context;

		// 画素の位置に合わせるため、変形を外して描く。
		context.set_transform(Affine::IDENTITY);
		context.set_paint(Image {
			image: ImageSource::Pixmap(Arc::new(pixmap)),
			sampler: ImageSampler::default(),
		});
		context.set_paint_transform(Affine::translate((left, top)));

		if let Some(shape) = clip {
			let outline = clip_path(shape, transform, (context.width(), context.height()));

			context.push_clip_path(&(transform * outline));
		}

		context.fill_rect(&place);

		if clip.is_some() {
			context.pop_clip();
		}

		context.reset_paint_transform();
		context.set_transform(transform);
	}

	/// 準備した命令のうち、`area` の部分を `pixels` に描く。
	fn rasterize(&mut self, scene: &Scene, area: Area, pixels: &mut [u8]) {
		let Some(target) = PixmapMut::new(area.width(), area.height(), pixels) else {
			return;
		};
		let settings = RasterizerSettings {
			target_init: TargetInit::Clear(color(scene.background)),
			offset: (-i32::from(area.left), -i32::from(area.top)),
			..RasterizerSettings::default()
		};

		self.context
			.render_with(target, &mut self.resources, settings);
	}

	/// 命令を1つ描く。
	fn command(&mut self, command: &Command, transforms: &mut Vec<Affine>) {
		let context = &mut self.context;

		match command {
			Command::Fill { shape, brush } => {
				set_brush(context, brush);

				match shape.is_sharp() {
					true => context.fill_rect(&rect(shape.rect)),
					false => context.fill_path(&path(shape)),
				}

				context.reset_paint_transform();
			}
			Command::Ring {
				outer,
				inner,
				color: paint,
			} => {
				// 内側を逆向きにたどって引く。偶奇の規則では、幅のない辺で重なる縁に線が残る。
				let mut ring = path(outer);

				ring.extend(path(inner).reverse_subpaths());
				context.set_paint(color(*paint));
				context.fill_path(&ring);
			}
			Command::Quad {
				points,
				color: paint,
			} => {
				context.set_paint(color(*paint));
				context.fill_path(&quad_path(points));
			}
			Command::Path { path, rule, brush } => {
				set_brush(context, brush);
				context.set_fill_rule(match rule {
					FillRule::NonZero => Fill::NonZero,
					FillRule::EvenOdd => Fill::EvenOdd,
				});
				context.fill_path(&vector_path(path));
				context.set_fill_rule(Fill::NonZero);
				context.reset_paint_transform();
			}
			Command::Stroke {
				path,
				stroke: line,
				brush,
			} => {
				set_brush(context, brush);
				context.set_stroke(stroke(line));
				context.stroke_path(&vector_path(path));
				context.reset_paint_transform();
			}
			Command::Shadow {
				shape,
				blur,
				color: paint,
				cutout,
			} => {
				let deviation = blur / 2.0;
				let area = shadow_path(shape, deviation, cutout.as_ref());

				context.set_paint(color(*paint));
				context.set_fill_rule(Fill::EvenOdd);

				// ぼかさない影は、形のとおりに塗る。
				if deviation <= 0.0 {
					context.push_clip_path(&area);
					context.set_fill_rule(Fill::NonZero);
					context.fill_path(&path(shape));
					context.pop_clip();
					return;
				}

				let radii = shape.fitted().radii;
				let radius = radii[0].width;

				// ぼかす関数は半径を1つしか取れないので、角ごとに違う丸みは濃さの画像にする。
				if (radii.iter()).any(|size| size.width != radius || size.height != radius) {
					let mask = shadow::soften(shape, deviation);

					context.set_paint(Image {
						image: ImageSource::Pixmap(Arc::new(tinted(&mask, *paint))),
						sampler: ImageSampler::default(),
					});
					context.set_paint_transform(mask.place);
					context.fill_path(&area);
					context.reset_paint_transform();
					context.set_fill_rule(Fill::NonZero);
					return;
				}

				context.fill_blurred_rounded_rect_in(
					&area,
					&rect(shape.rect),
					radius,
					deviation * SHADOW_SCALE,
					false,
				);
				context.set_fill_rule(Fill::NonZero);
			}
			Command::Glyphs(run) => self.glyphs(run, transforms),
			// 文字列のままの命令は、字形を持たないTextSystemだけが作る。
			Command::Text(_) => {}
			Command::Image {
				id,
				rect: target,
				clip,
			} => {
				if let Some(image) = self.images.get(id) {
					let fit = fit_image(*target, image.width(), image.height());

					context.set_paint(Image {
						image: ImageSource::Pixmap(image.clone()),
						sampler: ImageSampler::default(),
					});
					context.set_paint_transform(fit);
					let transform = transforms.last().copied().unwrap_or_default();

					context.push_clip_path(&clip_path(
						clip,
						transform,
						(context.width(), context.height()),
					));
					context.fill_rect(&rect(*target));
					context.pop_clip();
					context.reset_paint_transform();
				}
			}
			Command::PushClip(shape) => match shape.is_sharp() {
				true => context.push_clip_rect(&rect(shape.rect)),
				false => {
					let transform = transforms.last().copied().unwrap_or_default();

					context.push_clip_path(&clip_path(
						shape,
						transform,
						(context.width(), context.height()),
					));
				}
			},
			Command::PopClip => context.pop_clip(),
			Command::PushOpacity(opacity) => context.push_opacity_layer(*opacity),
			Command::PopOpacity => context.pop_layer(),
			// 効果は [`Self::run`] が別の作業領域で描く。
			Command::PushFilter(_)
			| Command::PopFilter
			| Command::PushProjection { .. }
			| Command::PopProjection
			| Command::Backdrop { .. } => {}
			Command::PushTransform(transform) => {
				let last = transforms.last().copied().unwrap_or_default();

				transforms.push(last * affine(transform));
				self.apply(transforms);
			}
			Command::PopTransform => {
				transforms.pop();
				self.apply(transforms);
			}
		}
	}

	/// 一番内側の変形を使う。
	fn apply(&mut self, transforms: &[Affine]) {
		let last = transforms.last().copied().unwrap_or_default();

		self.context.set_transform(last);
	}

	/// 字形を描く。
	fn glyphs(&mut self, run: &GlyphRun, transforms: &[Affine]) {
		let last = transforms.last().copied().unwrap_or_default();
		let [scale, skew_y, skew_x, scale_y, _, shift] = last.as_coeffs();
		let upright = skew_x == 0.0 && skew_y == 0.0 && scale == scale_y;
		// 傾いていなければ、基線を物理ピクセルに合わせて横線をくっきりさせる。
		let snap = |y: f32| match upright {
			true => (((f64::from(y) * scale_y + shift).round() - shift) / scale_y) as f32,
			false => y,
		};
		let glyphs = run.glyphs.iter().map(|glyph| Glyph {
			id: glyph.id,
			x: glyph.x,
			y: snap(glyph.y),
		});
		let bytes = Blob::from_raw_parts(run.font.bytes.clone(), run.font.id);
		let font = FontData::new(bytes, run.font.index);

		self.context.set_paint(color(run.color));
		let mut builder = self
			.context
			.glyph_run(&mut self.resources, &font)
			.font_size(run.font_size)
			.hint(false)
			.normalized_coords(&run.coords);

		if run.skew != 0.0 {
			let slope = f64::from(run.skew).to_radians().tan();

			// 正の角度は時計回り。yは下向きなので、上側を右へ寄せるには符号を反転する。
			builder = builder.glyph_transform(Affine::skew(-slope, 0.0));
		}

		if run.embolden {
			// ブラウザの合成太字とほぼ同じ太さにする。
			let amount = f64::from(run.font_size) / 36.0;
			let amount = Diagonal2::new(amount, amount);

			builder = builder.font_embolden(glifo::FontEmbolden::new(amount));
		}

		// 字形のない文字は空白になるだけなので、画面全体は止めない。
		let _ = builder.fill_glyphs(glyphs);
	}
}

/// 塗り方を選ぶ。描いた後に、塗り方だけに掛けた変形を戻すこと。
fn set_brush(context: &mut RenderContext, brush: &Brush) {
	let (paint, transform) = brush_paint(brush);

	context.set_paint(paint);
	context.set_paint_transform(transform);
}

/// 影の濃さに色を付けた画像を返す。
fn tinted(mask: &shadow::Mask, paint: Color) -> Pixmap {
	let opaque = [paint.r, paint.g, paint.b, 1.0].map(|value| value.clamp(0.0, 1.0));
	let opacity = paint.a.clamp(0.0, 1.0) * 255.0;
	let pixels = (mask.values.iter())
		.flat_map(|value| opaque.map(|channel| (channel * value * opacity).round() as u8))
		.collect();
	let metadata = PixelMetadata {
		may_have_transparency: true,
		alpha_type: ImageAlphaType::AlphaPremultiplied,
	};

	Pixmap::from_parts(pixels, mask.width, mask.height, metadata)
}

/// 描く範囲を決めるための、命令ごとの範囲。
#[derive(Clone, Copy)]
struct Places<'a> {
	areas: &'a [Area],
	drawn: Area,
}

/// 周りの画素を読んで描く命令かを返す。
fn reads_pixels(command: &Command) -> bool {
	matches!(
		command,
		Command::PushFilter(_) | Command::PushProjection { .. } | Command::Backdrop { .. }
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 同じ画素の画像は1枚分だけを持ち、違う画像や大きさの違う画像とは共有しない。
	#[test]
	fn equal_images_share_their_pixels() {
		let mut renderer = CpuRenderer::new();
		let red = [255, 0, 0, 255].repeat(4);
		let blue = [0, 0, 255, 255].repeat(4);

		assert!(renderer.set_image(1, 2, 2, red.clone()));
		assert!(renderer.set_image(2, 2, 2, red.clone()));
		assert!(renderer.set_image(3, 2, 2, blue));
		assert!(renderer.set_image(4, 4, 1, red.clone()));
		assert!(Arc::ptr_eq(&renderer.images[&1], &renderer.images[&2]));
		assert!(!Arc::ptr_eq(&renderer.images[&1], &renderer.images[&3]));
		assert!(!Arc::ptr_eq(&renderer.images[&1], &renderer.images[&4]));

		// 片方を手放しても、もう片方は使える。
		renderer.remove_image(1);
		assert_eq!(renderer.images[&2].data_as_u8_slice(), red);
	}
}
