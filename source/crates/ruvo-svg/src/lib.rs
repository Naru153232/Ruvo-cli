//! SVG を読み、共通の描画命令に直す。
//!
//! 主な機能
//! - 図形、変形、不透明度、塗り、線、グラデーション
//! - 四角形の `clipPath`
//! - 対応していない機能の一覧
//!
//! 外部のファイルと URL は読まない。

mod paint;

use std::sync::Arc;

use ruvo_platform::{Command, PathSegment, Point, Rect, Size, Transform, VectorImage, VectorPath};
use usvg::tiny_skia_path as sk;

/// 要素の入れ子の上限。読み込みも変換も再帰するので、小さいスタックに収まる値にする。
const MAX_DEPTH: u32 = 128;

/// 変換の途中の結果。
#[derive(Default)]
struct Converter {
	commands: Vec<Command>,
	/// 描かなかった機能の名前。同じものは1つにまとめる。
	unsupported: Vec<&'static str>,
}

/// SVG を読む。
pub fn parse(data: &[u8]) -> Result<VectorImage, String> {
	let options = usvg::Options {
		max_depth: MAX_DEPTH,
		..usvg::Options::default()
	};
	// 画像の中の SVG として読むと、外のファイルを開かない。
	let tree = usvg::Tree::from_data_nested(data, &options, &usvg::Resolvers::default())
		.map_err(|error| error.to_string())?;
	let size = tree.size();
	let mut converter = Converter::default();

	converter.group(tree.root());

	if has_text(data) {
		converter.skip("text");
	}

	Ok(VectorImage {
		size: Size {
			width: size.width(),
			height: size.height(),
		},
		commands: converter.commands,
		unsupported: converter.unsupported,
	})
}

/// `text` 要素があるかを、文字列から調べる。usvg は、文字の機能がないと要素ごと捨てる。
fn has_text(data: &[u8]) -> bool {
	data.windows(5)
		.any(|part| part == b"<text" || part == b":text")
}

impl Converter {
	/// 描けない機能を覚える。
	fn skip(&mut self, name: &'static str) {
		if !self.unsupported.contains(&name) {
			self.unsupported.push(name);
		}
	}

	/// 要素のまとまりを変換する。
	fn group(&mut self, group: &usvg::Group) {
		let clip = match group.clip_path().map(clip_rect) {
			None => None,
			Some(Clip::Rect(rect)) => Some(rect),
			Some(Clip::Unsupported) => {
				self.skip("clip-path");
				None
			}
		};

		self.report_effects(group);
		let transform = group.transform();
		let opacity = group.opacity().get();

		if !transform.is_identity() {
			self.commands
				.push(Command::PushTransform(matrix(transform)));
		}

		if opacity < 1.0 {
			self.commands.push(Command::PushOpacity(opacity));
		}

		if let Some(rect) = clip {
			self.commands.push(Command::PushClip(rect.into()));
		}

		for node in group.children() {
			self.node(node);
		}

		if clip.is_some() {
			self.commands.push(Command::PopClip);
		}

		if opacity < 1.0 {
			self.commands.push(Command::PopOpacity);
		}

		if !transform.is_identity() {
			self.commands.push(Command::PopTransform);
		}
	}

	/// 描けない効果を記録する。効果のない形はそのまま描く。
	fn report_effects(&mut self, group: &usvg::Group) {
		if group.mask().is_some() {
			self.skip("mask");
		}

		if !group.filters().is_empty() {
			self.skip("filter");
		}

		if group.blend_mode() != usvg::BlendMode::Normal {
			self.skip("mix-blend-mode");
		}
	}

	/// 1つの要素を変換する。
	fn node(&mut self, node: &usvg::Node) {
		match node {
			usvg::Node::Group(group) => self.group(group),
			usvg::Node::Path(path) => self.path(path),
			usvg::Node::Image(_) => self.skip("image"),
			usvg::Node::Text(_) => self.skip("text"),
		}
	}

	/// 図形の塗りと線を、指定された順に描く。
	fn path(&mut self, path: &usvg::Path) {
		if !path.is_visible() {
			return;
		}

		let stroke_first = path.paint_order() == usvg::PaintOrder::StrokeAndFill;

		if stroke_first {
			self.stroke(path);
		}

		self.fill(path);

		if !stroke_first {
			self.stroke(path);
		}
	}
}

/// 切り抜く形を、描画命令で表せるか。
enum Clip {
	Rect(Rect),
	Unsupported,
}

/// 切り抜く形が、傾いていない1つの四角形なら返す。中身のない `clipPath` はすべてを隠す。
fn clip_rect(clip: &usvg::ClipPath) -> Clip {
	let transform = clip.transform();

	if clip.clip_path().is_some() || transform.has_skew() {
		return Clip::Unsupported;
	}

	match clip.root().children() {
		[] => Clip::Rect(Rect::default()),
		[usvg::Node::Path(path)] => {
			let shape = path.data().clone().transform(transform);

			shape
				.as_ref()
				.and_then(as_rect)
				.map_or(Clip::Unsupported, Clip::Rect)
		}
		_ => Clip::Unsupported,
	}
}

/// 4つの角だけを順に通る形なら、その四角形を返す。
fn as_rect(path: &sk::Path) -> Option<Rect> {
	let bounds = path.bounds();
	let (left, top) = (bounds.left(), bounds.top());
	let (right, bottom) = (bounds.right(), bounds.bottom());
	let mut corners: Vec<sk::Point> = Vec::new();

	for (index, segment) in path.segments().enumerate() {
		match segment {
			sk::PathSegment::MoveTo(point) if index == 0 => corners.push(point),
			sk::PathSegment::LineTo(point) => corners.push(point),
			sk::PathSegment::Close => {}
			_ => return None,
		}
	}

	if corners.len() == 5 && corners.first() == corners.last() {
		corners.pop();
	}

	let is_corner = |point: &sk::Point| {
		(point.x == left || point.x == right) && (point.y == top || point.y == bottom)
	};
	// 隣の角とは、縦か横のどちらか一方だけが違う。
	let is_ring = (0..corners.len()).all(|index| {
		let (here, next) = (corners[index], corners[(index + 1) % corners.len()]);

		(here.x == next.x) != (here.y == next.y)
	});

	(corners.len() == 4 && corners.iter().all(is_corner) && is_ring)
		.then(|| Rect::new(left, top, right - left, bottom - top))
}

/// 変形の並びを合わせる。
fn matrix(from: sk::Transform) -> Transform {
	Transform([from.sx, from.ky, from.kx, from.sy, from.tx, from.ty])
}

/// 点を直す。
fn point(from: sk::Point) -> Point {
	Point {
		x: from.x,
		y: from.y,
	}
}

/// パスを共通の形に直す。
fn vector_path(path: &sk::Path) -> Arc<VectorPath> {
	let segments = path.segments().map(|segment| match segment {
		sk::PathSegment::MoveTo(to) => PathSegment::Move(point(to)),
		sk::PathSegment::LineTo(to) => PathSegment::Line(point(to)),
		sk::PathSegment::QuadTo(control, to) => PathSegment::Quad(point(control), point(to)),
		sk::PathSegment::CubicTo(first, second, to) => {
			PathSegment::Cubic(point(first), point(second), point(to))
		}
		sk::PathSegment::Close => PathSegment::Close,
	});

	Arc::new(VectorPath(segments.collect()))
}
