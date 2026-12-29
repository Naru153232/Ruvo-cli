//! 塗りと線を、描画命令に直す。

use ruvo_platform::{Brush, Color, Command, FillRule, LineCap, LineJoin, Point, Size, Stroke};
use usvg::tiny_skia_path as sk;

use crate::{Converter, matrix, vector_path};

/// グラデーションの線を塗る形に直すときの細かさ。拡大しても角が目立たない値にする。
const STROKE_DETAIL: f32 = 8.0;

/// 色と、その座標の変形。
struct Paint {
	brush: Brush,
	/// グラデーションの座標から、図形の座標への変形。
	transform: sk::Transform,
}

impl Converter {
	/// 図形の内側を塗る。
	pub(crate) fn fill(&mut self, path: &usvg::Path) {
		let Some(fill) = path.fill() else {
			return;
		};
		let rule = match fill.rule() {
			usvg::FillRule::NonZero => FillRule::NonZero,
			usvg::FillRule::EvenOdd => FillRule::EvenOdd,
		};

		if let Some(paint) = self.paint(fill.paint(), fill.opacity().get()) {
			self.fill_shape(path.data(), rule, paint);
		}
	}

	/// 図形の線を引く。共通の線は変形した色を扱わないので、グラデーションは塗る形に直す。
	pub(crate) fn stroke(&mut self, path: &usvg::Path) {
		let Some(stroke) = path.stroke() else {
			return;
		};
		let Some(paint) = self.paint(stroke.paint(), stroke.opacity().get()) else {
			return;
		};

		if matches!(paint.brush, Brush::Solid(_)) {
			self.commands.push(Command::Stroke {
				path: vector_path(path.data()),
				stroke: line(stroke),
				brush: paint.brush,
			});
			return;
		}

		let style = stroke.to_tiny_skia();
		let dashed = style
			.dash
			.as_ref()
			.and_then(|dash| path.data().dash(dash, STROKE_DETAIL));
		let outline = dashed.as_ref().unwrap_or(path.data());

		if let Some(shape) = outline.stroke(&style, STROKE_DETAIL) {
			self.fill_shape(&shape, FillRule::NonZero, paint);
		}
	}

	/// 形を塗る。色の座標が変形していれば、形を逆に変形してから、まとめて元に戻す。
	fn fill_shape(&mut self, shape: &sk::Path, rule: FillRule, paint: Paint) {
		let Paint { brush, transform } = paint;

		if transform.is_identity() {
			self.commands.push(Command::Path {
				path: vector_path(shape),
				rule,
				brush,
			});
			return;
		}

		let inverse = transform.invert();
		let shape = inverse.and_then(|inverse| shape.clone().transform(inverse));

		// 面積のない図形のグラデーションは描かない。
		if let Some(shape) = shape {
			self.commands
				.push(Command::PushTransform(matrix(transform)));
			self.commands.push(Command::Path {
				path: vector_path(&shape),
				rule,
				brush,
			});
			self.commands.push(Command::PopTransform);
		}
	}

	/// 色を直す。描けない種類なら `None`。
	fn paint(&mut self, paint: &usvg::Paint, opacity: f32) -> Option<Paint> {
		match paint {
			usvg::Paint::Color(value) => Some(Paint {
				brush: Brush::Solid(color(*value, opacity)),
				transform: sk::Transform::identity(),
			}),
			usvg::Paint::LinearGradient(gradient) => {
				self.report_spread(gradient.spread_method());
				Some(Paint {
					brush: Brush::Linear {
						from: Point {
							x: gradient.x1(),
							y: gradient.y1(),
						},
						to: Point {
							x: gradient.x2(),
							y: gradient.y2(),
						},
						stops: stops(gradient.stops(), opacity),
					},
					transform: gradient.transform(),
				})
			}
			usvg::Paint::RadialGradient(gradient) => {
				self.report_spread(gradient.spread_method());

				if gradient.fx() != gradient.cx() || gradient.fy() != gradient.cy() {
					self.skip("radialGradient fx, fy");
				}

				let radius = gradient.r().get();

				Some(Paint {
					brush: Brush::Radial {
						center: Point {
							x: gradient.cx(),
							y: gradient.cy(),
						},
						radii: Size {
							width: radius,
							height: radius,
						},
						stops: stops(gradient.stops(), opacity),
					},
					transform: gradient.transform(),
				})
			}
			usvg::Paint::Pattern(_) => {
				self.skip("pattern");
				None
			}
		}
	}

	/// 端の色で埋めない繰り返しは描けないことを覚える。
	fn report_spread(&mut self, method: usvg::SpreadMethod) {
		if method != usvg::SpreadMethod::Pad {
			self.skip("spreadMethod");
		}
	}
}

/// 線の引き方を、共通の形に直す。
fn line(from: &usvg::Stroke) -> Stroke {
	let cap = match from.linecap() {
		usvg::LineCap::Butt => LineCap::Butt,
		usvg::LineCap::Round => LineCap::Round,
		usvg::LineCap::Square => LineCap::Square,
	};
	// `miter-clip` と `arcs` は、尖らせる角として描く。
	let join = match from.linejoin() {
		usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => LineJoin::Miter,
		usvg::LineJoin::Round => LineJoin::Round,
		usvg::LineJoin::Bevel => LineJoin::Bevel,
	};
	let mut dash = from.dasharray().unwrap_or_default().to_vec();

	// 奇数個の指定は、2回繰り返して偶数個にする。
	if dash.len() % 2 == 1 {
		dash.extend_from_within(..);
	}

	Stroke {
		width: from.width().get(),
		cap,
		join,
		miter_limit: from.miterlimit().get(),
		dash,
		dash_offset: from.dashoffset(),
	}
}

/// 色に不透明度を合わせる。
fn color(value: usvg::Color, opacity: f32) -> Color {
	let color = Color::from_rgba8(value.red, value.green, value.blue, 255);

	Color {
		a: opacity,
		..color
	}
}

/// グラデーションの色の位置を直す。
fn stops(from: &[usvg::Stop], opacity: f32) -> Vec<(f32, Color)> {
	from.iter()
		.map(|stop| {
			let alpha = stop.opacity().get() * opacity;

			(stop.offset().get(), color(stop.color(), alpha))
		})
		.collect()
}
