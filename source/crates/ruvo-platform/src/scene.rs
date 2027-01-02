//! 描画命令。何を描くかだけを表し、GPU、CPU、Canvas 2Dなどの描き方には依存しない。
//!
//! 座標は論理ピクセル。描画側は [`Scene::scale`] を掛けて物理ピクセルにする。
//! `Push*` は対応する `Pop*` まで効き、必ず対になる。

use std::rc::Rc;
use std::sync::Arc;

use crate::filter::Filter;
use crate::{Color, ImageId, Point, Projection, Rect, RoundedRect, Size, TextStyle, Transform};

/// 1画面分の描画命令。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
	pub size: Size,
	pub scale: f32,
	/// 最初に描画面全体を塗る色。
	pub background: Color,
	pub commands: Vec<Command>,
}

/// 主な画面をスクロールしている間、前に描いた画素を使い回すための面。
///
/// 画面全体の命令は前のままにし、`rect` の中だけを、先に描いた中身をずらして置き換える。
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollLayer {
	/// 下に敷く画面の番号。変わったら描き直す。
	pub base: u64,
	/// 中身の番号。変わったら描き直す。
	pub key: u64,
	/// 画面の中で中身を見せる枠。
	pub rect: Rect,
	/// 中身の上端から、枠に見せる位置までの距離。
	pub shift: f32,
	/// 上下に余分を付けた中身。背景は不透明。
	pub content: Rc<Scene>,
	/// 最後に重ねるスクロールバー。
	pub bars: Vec<(Rect, Color)>,
}

/// 画面の大きさに近い要素が、平行移動か濃さの変化で動いている間の、手前の面。
///
/// ホストは一度描いた画素を OS のレイヤーに置き、動きはレイヤーの位置と濃さで表す。
/// 下の面も手前の面も、命令が前と同じなら描き直さなくてよい。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Front {
	/// 動かす前の位置に描いた命令。背景は透明。
	pub scene: Scene,
	/// 動かす量。
	pub offset: Point,
	pub opacity: f32,
	/// 動かした後に見せる範囲。
	pub clip: Rect,
}

/// 描画命令で表した画像。大きさを変えてもぼけない。
#[derive(Debug, Clone)]
pub struct VectorImage {
	/// 命令の座標の範囲。左上が原点。
	pub size: Size,
	pub commands: Vec<Command>,
	/// 元のファイルで使われていて、描かなかった機能の名前。
	pub unsupported: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
	Fill {
		shape: RoundedRect,
		brush: Brush,
	},
	/// 四辺の色が同じ枠線。`outer` の内側かつ `inner` の外側を塗る。
	Ring {
		outer: RoundedRect,
		inner: RoundedRect,
		color: Color,
	},
	/// 凸四角形。辺ごとに色が違う枠線に使う。
	Quad {
		points: [Point; 4],
		color: Color,
	},
	/// 直線と曲線で囲んだ部分を塗る。閉じていない部分は、始点と結んで塗る。
	Path {
		path: Arc<VectorPath>,
		rule: FillRule,
		brush: Brush,
	},
	/// 直線と曲線に沿って線を引く。
	Stroke {
		path: Arc<VectorPath>,
		stroke: Stroke,
		brush: Brush,
	},
	/// ぼかした影。`blur` はCSSの値で、標準偏差はその半分。`cutout` の内側には描かない。
	Shadow {
		shape: RoundedRect,
		blur: f32,
		color: Color,
		cutout: Option<RoundedRect>,
	},
	/// 字形まで決まった文字。フォントを読めるプラットフォームの [`TextSystem`] が作る。
	///
	/// [`TextSystem`]: crate::TextSystem
	Glyphs(GlyphRun),
	/// 文字列のままの1行。字形をOSやブラウザに任せる [`TextSystem`] が作る。
	///
	/// [`TextSystem`]: crate::TextSystem
	Text(TextRun),
	/// 画像全体を `rect` に合わせ、`clip` の内側だけを描く。
	Image {
		id: ImageId,
		rect: Rect,
		clip: RoundedRect,
	},
	PushClip(RoundedRect),
	/// パスの内側だけを描く。[`Command::PopClip`] で戻す。
	PushClipPath {
		path: Arc<VectorPath>,
		rule: FillRule,
	},
	PopClip,
	/// ここから対応する [`Command::PopOpacity`] までを1枚にまとめ、半透明にする。
	PushOpacity(f32),
	PopOpacity,
	/// ここから対応する [`Command::PopFilter`] までを1枚にまとめ、効果をかけて重ねる。
	PushFilter(Vec<Filter>),
	PopFilter,
	/// ここから対応する [`Command::PopMask`] までを1枚にまとめ、別に描いた命令の不透明度を掛けて
	/// 重ねる。命令が何も塗らない部分は見えなくなる。
	PushMask(Rc<Vec<Command>>),
	PopMask,
	/// ここまでに描いた内容のうち、`shape` の中に効果をかける。
	Backdrop {
		shape: RoundedRect,
		filters: Vec<Filter>,
		/// あれば、この形の内側にも限る。`shape` はこの形を囲む。
		outline: Option<Arc<VectorPath>>,
	},
	/// 外側の変形の内側に重ねる。
	PushTransform(Transform),
	PopTransform,
	/// ここから対応する [`Command::PopProjection`] までを1枚の平面にまとめ、奥行きのある空間に
	/// 置いて重ねる。`area` は中身が収まる範囲で、中の座標で表す。
	PushProjection {
		area: Rect,
		matrix: Projection,
	},
	PopProjection,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Brush {
	Solid(Color),
	/// `from` から `to` への線形グラデーション。位置は0から1の昇順。
	Linear {
		from: Point,
		to: Point,
		stops: Vec<(f32, Color)>,
	},
	/// `center` から外側への円形グラデーション。`radii` の楕円の上が位置1。半径は正の値。
	Radial {
		center: Point,
		radii: Size,
		stops: Vec<(f32, Color)>,
	},
	/// `center` のまわりを1周するグラデーション。`angle` は位置0の向きで、上を0とする時計回りの
	/// ラジアン。
	Conic {
		center: Point,
		angle: f32,
		stops: Vec<(f32, Color)>,
	},
}

/// 直線と曲線をつないだ形。`Move` で始まり、`Close` の後も `Move` で始める。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VectorPath(pub Vec<PathSegment>);

/// 今の点から次の点への移動。最後の値が次の点になる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSegment {
	Move(Point),
	Line(Point),
	/// 制御点が1つの曲線。
	Quad(Point, Point),
	/// 制御点が2つの曲線。
	Cubic(Point, Point, Point),
	Close,
}

/// 形が重なる部分の塗り方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FillRule {
	#[default]
	NonZero,
	EvenOdd,
}

/// 線の引き方。線はパスを中央にして引く。
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
	/// 正の値。
	pub width: f32,
	pub cap: LineCap,
	pub join: LineJoin,
	/// 尖らせる角の長さの、太さに対する上限。超えた角は切り落とす。
	pub miter_limit: f32,
	/// 線と隙間の長さの繰り返し。偶数個で、合計は正の値。空なら実線。
	pub dash: Vec<f32>,
	pub dash_offset: f32,
}

impl Default for Stroke {
	/// 太さ1の実線を返す。
	fn default() -> Self {
		Self {
			width: 1.0,
			cap: LineCap::default(),
			join: LineJoin::default(),
			miter_limit: 10.0,
			dash: Vec::new(),
			dash_offset: 0.0,
		}
	}
}

/// 線の端の形。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineCap {
	#[default]
	Butt,
	Round,
	Square,
}

/// 線の角の形。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineJoin {
	#[default]
	Miter,
	Round,
	Bevel,
}

/// 同じフォントと色の、位置が決まった字形の並び。
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
	pub font: FontData,
	pub font_size: f32,
	pub color: Color,
	/// 可変フォントの正規化した座標(2.14固定小数点)。
	pub coords: Arc<[i16]>,
	/// 斜体のないフォントを傾ける角度(度)。正の値で文字の上側が右へ寄る。
	pub skew: f32,
	/// 太字のないフォントを太らせるか。
	pub embolden: bool,
	/// 字形の基線の左端の位置。
	pub glyphs: Vec<Glyph>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
	pub id: u32,
	pub x: f32,
	pub y: f32,
}

/// フォントファイルの中身。描画側は `id` と `index` をキャッシュのキーに使える。
#[derive(Clone)]
pub struct FontData {
	pub id: u64,
	/// フォントコレクションの中の番号。
	pub index: u32,
	pub bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
}

impl PartialEq for FontData {
	/// 番号が同じなら中身も同じなので、大きなファイルは比べない。
	fn eq(&self, other: &Self) -> bool {
		(self.id, self.index) == (other.id, other.index)
	}
}

impl std::fmt::Debug for FontData {
	/// ファイルの中身は大きいので番号だけを表示する。
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "FontData({}, {})", self.id, self.index)
	}
}

/// 同じ書式の1行分の文字列。
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
	pub text: String,
	pub style: TextStyle,
	/// 基線の左端の位置。
	pub origin: Point,
}
