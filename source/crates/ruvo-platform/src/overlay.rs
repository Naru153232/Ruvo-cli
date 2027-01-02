//! 描画面の上に重ねる OS の表示。
//!
//! 動画のように Engine が画素を描けないものは、ホストが OS の表示を描画面の上に置く。Engine は
//! 要素ごとの位置、切り抜き、見せるかを決め、変わったときだけ一覧で渡す。WebView も同じ形で足す。

use crate::{Color, Control, NodeId, Rect};

/// 重ねる表示の一覧の一件。座標は画面の左上からの論理ピクセル。
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
	/// 重ねる要素。同じ要素なら、一覧が変わっても同じ表示を使い続ける。
	pub node: NodeId,
	pub content: OverlayContent,
	/// 要素の中身の枠。変形があるときは、それを囲む四角形にする。
	pub frame: Rect,
	/// 見える範囲。祖先のはみ出しの切り抜きと画面の範囲を重ねたもの。
	pub clip: Rect,
	/// 偽なら隠す。手前に固定の要素が重なったときや、透明なときに偽になる。
	pub visible: bool,
	/// 透明なモーダルの背後で表示を保ち、操作と読み上げだけを止める。
	pub blocked: bool,
	/// 手前の面に分けた、動いている画面の中の表示。手前の面よりも上に重ねる。
	pub lifted: bool,
}

/// 重ねる表示の中身。
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayContent {
	/// 開いた動画の再生。`media` は [`crate::Platform::open_media`] の番号。
	Video {
		media: u64,
		fit: VideoFit,
		/// OS の再生操作を見せるか。対応しないホストは無視する。
		controls: bool,
	},
	/// アプリのネイティブの UI 部品。
	Native {
		/// 部品を持つ機能の名前。`app_` で始まる。
		module: String,
		/// `{"instance":番号,"props":{...}}` の JSON。
		data: String,
		/// 部品の子の絵柄。OS の部品に画像で渡すホストだけが使う。今は iOS のタブバー。
		icons: Vec<Option<crate::Scene>>,
	},
	/// スイッチなどの、OS の操作部品。
	Control(Control),
	/// OS のガラス。後ろの描画面をぼかす。手前の中身は、ホストがこの表示より上に別の面で描く。
	Glass {
		/// 背景がより透ける種類か。
		clear: bool,
		tint: Option<Color>,
		/// 角の丸み。
		radius: f32,
		/// 触れている間に OS のガラスを反応させるか。反応の指定がない OS では使わない。
		interactive: bool,
		/// 近いガラスをつなげるまとまりの要素と、つなげる距離。
		container: Option<(crate::NodeId, f32)>,
	},
}

/// 枠と縦横比が違うときの合わせ方。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoFit {
	/// 全体を見せ、余りは空ける。
	#[default]
	Contain,
	/// 枠を埋め、はみ出しは切る。
	Cover,
	/// 縦横比を変えて枠に合わせる。
	Fill,
}

impl VideoFit {
	/// SDK の名前を読む。知らない名前は既定値。
	pub fn parse(name: Option<&str>) -> Self {
		match name {
			Some("cover") => Self::Cover,
			Some("fill") => Self::Fill,
			_ => Self::Contain,
		}
	}

	/// 数字だけを渡すホストのための番号。
	pub fn code(self) -> u32 {
		match self {
			Self::Contain => 0,
			Self::Cover => 1,
			Self::Fill => 2,
		}
	}
}

impl Overlay {
	/// 数字だけを渡すホストのための並び。要素、動画の番号、合わせ方、操作、見せるか、枠の 4 値、
	/// 切り抜きの 4 値の 13 個で、座標には `scale` を掛ける。
	///
	/// ネイティブの部品は含まないので None。
	pub fn encode(&self, scale: f32) -> Option<[f64; 13]> {
		let OverlayContent::Video {
			media,
			fit,
			controls,
		} = &self.content
		else {
			return None;
		};
		let (media, fit, controls) = (*media, *fit, *controls);
		let at = |value: f32| f64::from(value * scale);

		Some([
			self.node as f64,
			media as f64,
			f64::from(fit.code()),
			f64::from(u8::from(controls)),
			f64::from(u8::from(self.visible)),
			at(self.frame.x),
			at(self.frame.y),
			at(self.frame.width),
			at(self.frame.height),
			at(self.clip.x),
			at(self.clip.y),
			at(self.clip.width),
			at(self.clip.height),
		])
	}
}
