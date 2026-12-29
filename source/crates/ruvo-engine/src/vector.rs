//! 直線と曲線の形を作る。SVGの `d` 属性の書き方と、角丸の四角形に対応する。

use std::f64::consts::{FRAC_PI_2, TAU};

use ruvo_platform::{PathSegment, Point, RoundedRect, Size, VectorPath};

/// 1つのパスに含められる直線と曲線の数。
const MAX_SEGMENTS: usize = 100_000;
/// 座標の絶対値の上限。計算の途中で無限大になる値を、描画側へ渡さない。
const MAX_POSITION: f64 = 1_000_000.0;
/// これ以下の半径の弧は、直線として引く。
const MIN_RADIUS: f64 = 1e-6;
/// 4分の1の円を曲線1本で表すときの、半径に対する制御点の距離。
const QUARTER: f32 = 0.552_284_8;

/// 倍精度の座標。相対座標を足し続けても、誤差が目立たないようにする。
type Position = (f64, f64);

/// 角丸の四角形を、左上の角の後から時計回りにたどるパスにする。
pub fn rounded_rect(shape: &RoundedRect) -> VectorPath {
	let rect = shape.rect;
	let (left, top, right, bottom) = (rect.x, rect.y, rect.right(), rect.bottom());
	// 角の位置と、そこへ入る向きと出る向き。
	let corners = [
		((right, top), (1.0, 0.0), (0.0, 1.0), shape.radii[1]),
		((right, bottom), (0.0, 1.0), (-1.0, 0.0), shape.radii[2]),
		((left, bottom), (-1.0, 0.0), (0.0, -1.0), shape.radii[3]),
		((left, top), (0.0, -1.0), (1.0, 0.0), shape.radii[0]),
	];
	let mut segments = vec![PathSegment::Move(Point {
		x: left + shape.radii[0].width,
		y: top,
	})];

	for ((x, y), enter, leave, radius) in corners {
		let Size { width, height } = radius;
		// 半径に対する割合の分だけ、角から離れた点。
		let before = |part: f32| Point {
			x: x - enter.0 * width * part,
			y: y - enter.1 * height * part,
		};
		let after = |part: f32| Point {
			x: x + leave.0 * width * part,
			y: y + leave.1 * height * part,
		};

		segments.push(PathSegment::Line(before(1.0)));

		if width > 0.0 && height > 0.0 {
			let control = 1.0 - QUARTER;

			segments.push(PathSegment::Cubic(
				before(control),
				after(control),
				after(1.0),
			));
		}
	}

	segments.push(PathSegment::Close);
	VectorPath(segments)
}

/// SVGの `d` 属性を読む。円弧は曲線に変える。1か所でも読めなければ、全体をエラーにする。
pub fn parse(text: &str) -> Result<VectorPath, String> {
	let mut reader = Reader {
		text: text.as_bytes(),
		index: 0,
	};
	let mut pen = Pen::default();
	let mut command = None;

	loop {
		reader.skip_blank();

		let Some(byte) = reader.peek() else {
			break;
		};

		if byte.is_ascii_alphabetic() {
			reader.index += 1;
			command = Some(byte);
		} else if command.is_none_or(|command| command.eq_ignore_ascii_case(&b'z')) {
			return Err(reader.error("The command letter is missing"));
		}

		let name = command.unwrap_or_default();

		pen.draw(name, &mut reader)?;

		if pen.segments.len() > MAX_SEGMENTS {
			return Err(format!("A path can have up to {MAX_SEGMENTS} segments"));
		}

		// `M` に続く座標の組は、線を引く命令として読む。
		command = Some(match name {
			b'M' => b'L',
			b'm' => b'l',
			name => name,
		});
	}

	Ok(VectorPath(pen.segments))
}

/// 直前の曲線の制御点。`S` と `T` が、これを折り返して使う。
#[derive(Default)]
enum Handle {
	#[default]
	None,
	Quad(Position),
	Cubic(Position),
}

/// 線を引いている途中の状態。
#[derive(Default)]
struct Pen {
	segments: Vec<PathSegment>,
	at: Position,
	/// 今の部分の始点。閉じるとここへ戻る。
	start: Position,
	/// 始点へ移動する命令を、まだ出していないか。
	is_closed: bool,
	handle: Handle,
}

impl Pen {
	/// 命令を1つ読んで、線を加える。
	fn draw(&mut self, name: u8, reader: &mut Reader) -> Result<(), String> {
		let is_move = name.eq_ignore_ascii_case(&b'M');

		if self.segments.is_empty() && !is_move {
			return Err(reader.error("The first command must be M"));
		}

		// 小文字の命令は、今の点からの相対座標で書く。
		let base = match name.is_ascii_lowercase() {
			true => self.at,
			false => (0.0, 0.0),
		};
		let handle = std::mem::take(&mut self.handle);

		match name.to_ascii_uppercase() {
			b'M' => {
				self.at = reader.position(base)?;
				self.start = self.at;
				self.is_closed = false;
				self.segments.push(PathSegment::Move(point(self.at)));
			}
			b'L' => {
				let to = reader.position(base)?;

				self.line(to);
			}
			b'H' => {
				let x = reader.coordinate(base.0)?;

				self.line((x, self.at.1));
			}
			b'V' => {
				let y = reader.coordinate(base.1)?;

				self.line((self.at.0, y));
			}
			b'Q' => {
				let control = reader.position(base)?;
				let to = reader.position(base)?;

				self.quad(control, to);
			}
			b'T' => {
				let control = match handle {
					Handle::Quad(control) => self.mirror(control),
					Handle::None | Handle::Cubic(_) => self.at,
				};
				let to = reader.position(base)?;

				self.quad(control, to);
			}
			b'C' => {
				let first = reader.position(base)?;
				let second = reader.position(base)?;
				let to = reader.position(base)?;

				self.cubic(first, second, to);
			}
			b'S' => {
				let first = match handle {
					Handle::Cubic(control) => self.mirror(control),
					Handle::None | Handle::Quad(_) => self.at,
				};
				let second = reader.position(base)?;
				let to = reader.position(base)?;

				self.cubic(first, second, to);
			}
			b'A' => {
				let radii = (reader.coordinate(0.0)?.abs(), reader.coordinate(0.0)?.abs());
				let rotation = reader.coordinate(0.0)?.to_radians();
				let is_large = reader.flag()?;
				let is_clockwise = reader.flag()?;
				let to = reader.position(base)?;

				self.arc(radii, rotation, is_large, is_clockwise, to);
			}
			b'Z' => {
				if !self.is_closed {
					self.segments.push(PathSegment::Close);
				}

				self.at = self.start;
				self.is_closed = true;
			}
			_ => return Err(reader.error("Unknown command")),
		}

		Ok(())
	}

	/// 閉じた後に続けて線を引くとき、始点から新しい部分を始める。
	fn reopen(&mut self) {
		if self.is_closed {
			self.segments.push(PathSegment::Move(point(self.start)));
			self.is_closed = false;
		}
	}

	/// 直線を加える。
	fn line(&mut self, to: Position) {
		self.reopen();
		self.segments.push(PathSegment::Line(point(to)));
		self.at = to;
	}

	/// 制御点が1つの曲線を加える。
	fn quad(&mut self, control: Position, to: Position) {
		self.reopen();
		self.segments
			.push(PathSegment::Quad(point(control), point(to)));
		self.handle = Handle::Quad(control);
		self.at = to;
	}

	/// 制御点が2つの曲線を加える。
	fn cubic(&mut self, first: Position, second: Position, to: Position) {
		self.reopen();
		self.segments
			.push(PathSegment::Cubic(point(first), point(second), point(to)));
		self.handle = Handle::Cubic(second);
		self.at = to;
	}

	/// 今の点をはさんで反対側の点を返す。
	fn mirror(&self, control: Position) -> Position {
		(self.at.0 * 2.0 - control.0, self.at.1 * 2.0 - control.1)
	}

	/// 楕円の弧を、曲線の並びとして加える。計算はSVGの仕様の「端点から中心への変換」に従う。
	fn arc(
		&mut self,
		(mut rx, mut ry): (f64, f64),
		rotation: f64,
		is_large: bool,
		is_clockwise: bool,
		to: Position,
	) {
		let from = self.at;

		if from == to {
			return;
		}

		if rx <= MIN_RADIUS || ry <= MIN_RADIUS {
			return self.line(to);
		}

		let (sin, cos) = rotation.sin_cos();
		let (half_x, half_y) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
		// 楕円の軸に合わせて回した、2点の中央から見た始点。
		let (x, y) = (cos * half_x + sin * half_y, cos * half_y - sin * half_x);
		let reach = (x / rx).powi(2) + (y / ry).powi(2);

		// 2点に届かない半径は、届くまで広げる。
		if reach > 1.0 {
			rx *= reach.sqrt();
			ry *= reach.sqrt();
		}

		let distance = (x / rx).powi(2) + (y / ry).powi(2);
		let offset = (1.0 / distance - 1.0).max(0.0).sqrt();
		let offset = if is_large == is_clockwise {
			-offset
		} else {
			offset
		};
		let (inner_x, inner_y) = (offset * rx * y / ry, -offset * ry * x / rx);
		let center = (
			cos * inner_x - sin * inner_y + (from.0 + to.0) / 2.0,
			sin * inner_x + cos * inner_y + (from.1 + to.1) / 2.0,
		);
		let start = ((y - inner_y) / ry).atan2((x - inner_x) / rx);
		let end = ((-y - inner_y) / ry).atan2((-x - inner_x) / rx);
		let mut sweep = end - start;

		if is_clockwise && sweep < 0.0 {
			sweep += TAU;
		} else if !is_clockwise && sweep > 0.0 {
			sweep -= TAU;
		}

		// 曲線1本で表すのは、誤差が目立たない4分の1周までにする。
		let count = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0);
		let step = sweep / count;
		let reach = 4.0 / 3.0 * (step / 4.0).tan();
		let place = |u: f64, v: f64| {
			(
				center.0 + cos * rx * u - sin * ry * v,
				center.1 + sin * rx * u + cos * ry * v,
			)
		};

		for index in 0..count as usize {
			let (sin_a, cos_a) = (start + step * index as f64).sin_cos();
			let (sin_b, cos_b) = (start + step * (index + 1) as f64).sin_cos();
			let last = index + 1 == count as usize;

			self.cubic(
				place(cos_a - reach * sin_a, sin_a + reach * cos_a),
				place(cos_b + reach * sin_b, sin_b - reach * cos_b),
				if last { to } else { place(cos_b, sin_b) },
			);
		}

		// 弧の後の `S` は、弧の制御点を使わない。
		self.handle = Handle::None;
	}
}

/// 文字列を前から読む。
struct Reader<'a> {
	text: &'a [u8],
	index: usize,
}

impl Reader<'_> {
	/// 次の1文字を、進めずに返す。
	fn peek(&self) -> Option<u8> {
		self.text.get(self.index).copied()
	}

	/// 空白を飛ばす。
	fn skip_blank(&mut self) {
		while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
			self.index += 1;
		}
	}

	/// 空白と、1つまでのコンマを飛ばす。
	fn skip_comma(&mut self) {
		self.skip_blank();

		if self.peek() == Some(b',') {
			self.index += 1;
			self.skip_blank();
		}
	}

	/// 続く数字を飛ばし、その数を返す。
	fn skip_digits(&mut self) -> usize {
		let start = self.index;

		while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
			self.index += 1;
		}

		self.index - start
	}

	/// 符号があれば飛ばす。
	fn skip_sign(&mut self) {
		if matches!(self.peek(), Some(b'+' | b'-')) {
			self.index += 1;
		}
	}

	/// 数を1つ読む。後ろの区切りも飛ばす。
	fn number(&mut self) -> Result<f64, String> {
		self.skip_blank();

		let start = self.index;

		self.skip_sign();

		let mut digits = self.skip_digits();

		if self.peek() == Some(b'.') {
			self.index += 1;
			digits += self.skip_digits();
		}

		if digits == 0 {
			self.index = start;
			return Err(self.error("A number is missing"));
		}

		if matches!(self.peek(), Some(b'e' | b'E')) {
			let mark = self.index;

			self.index += 1;
			self.skip_sign();

			if self.skip_digits() == 0 {
				self.index = mark;
			}
		}

		let value = std::str::from_utf8(&self.text[start..self.index])
			.ok()
			.and_then(|text| text.parse().ok())
			.ok_or_else(|| self.error("Cannot read a number"))?;

		self.skip_separator();
		Ok(value)
	}

	/// 次も数なら、間の区切りを飛ばす。
	fn skip_separator(&mut self) {
		let mark = self.index;

		self.skip_comma();

		// 命令の前や末尾のコンマは残し、誤りとして見つける。
		if self.peek().is_none_or(|byte| byte.is_ascii_alphabetic()) {
			self.index = mark;
		}
	}

	/// 座標を1つ読み、基準に足す。
	fn coordinate(&mut self, base: f64) -> Result<f64, String> {
		let value = base + self.number()?;

		match value.abs() <= MAX_POSITION {
			true => Ok(value),
			false => Err(self.error("The coordinate is too large")),
		}
	}

	/// 座標の組を読み、基準に足す。
	fn position(&mut self, base: Position) -> Result<Position, String> {
		Ok((self.coordinate(base.0)?, self.coordinate(base.1)?))
	}

	/// 弧の向きを表す0か1を読む。`01` のように、区切らずに続けて書ける。
	fn flag(&mut self) -> Result<bool, String> {
		self.skip_blank();

		let value = match self.peek() {
			Some(b'0') => false,
			Some(b'1') => true,
			_ => return Err(self.error("Expected 0 or 1")),
		};

		self.index += 1;
		self.skip_separator();
		Ok(value)
	}

	/// 今の位置を付けた説明を作る。
	fn error(&self, message: &str) -> String {
		format!("Path character {}: {message}", self.index + 1)
	}
}

/// 描画側の精度にする。
fn point((x, y): Position) -> Point {
	Point {
		x: x as f32,
		y: y as f32,
	}
}
