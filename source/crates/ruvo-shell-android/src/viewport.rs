//! ウィンドウの状態を Engine の Viewport に直す。
//!
//! 主な機能
//! - 物理ピクセルから論理ピクセルへの変換
//! - セーフエリアと、キーボードに隠れる高さの計算
//! - 折り目の位置の変換

use ruvo_platform::{ColorScheme, Fold, Insets, Rect, Viewport};

/// Java 側が集めたウィンドウの状態。長さは物理ピクセル。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowMetrics {
	pub width: f32,
	pub height: f32,
	/// 論理ピクセル1つあたりの物理ピクセル数。
	pub density: f32,
	/// システムバーと切り欠きに隠れる幅。左、上、右、下の順。
	pub bars: [f32; 4],
	/// キーボードが下端から隠す高さ。ナビゲーションバーの高さを含む。
	pub ime_bottom: f32,
	/// OS の文字サイズの設定。標準を 1 とする倍率で、Engine が文字に掛ける。
	pub font_scale: f32,
	pub dark: bool,
	pub reduced_motion: bool,
	/// 高コントラスト文字の設定。
	pub high_contrast: bool,
	/// 折り目。長さは物理ピクセル。
	pub fold: Option<Fold>,
}

impl WindowMetrics {
	/// Viewport に直す。大きさが決まっていなければ `None`。
	pub fn viewport(&self) -> Option<Viewport> {
		let positive = |value: f32| value.is_finite() && value > 0.0;

		if ![self.width, self.height, self.density]
			.into_iter()
			.all(positive)
		{
			return None;
		}

		let logical = |value: f32| value.max(0.0) / self.density;
		let [left, top, right, bottom] = self.bars.map(logical);
		let mut viewport = Viewport::new(logical(self.width), logical(self.height), self.density);

		viewport.safe_area = Insets {
			top,
			right,
			bottom,
			left,
		};
		viewport.keyboard_height = logical(self.ime_bottom).min(viewport.height);
		viewport.reduced_motion = self.reduced_motion;
		viewport.font_scale = self.font_scale;
		viewport.high_contrast = self.high_contrast;
		viewport.fold = self.fold.map(|fold| Fold {
			bounds: Rect {
				x: fold.bounds.x / self.density,
				y: fold.bounds.y / self.density,
				width: logical(fold.bounds.width),
				height: logical(fold.bounds.height),
			},
			..fold
		});

		if self.dark {
			viewport.color_scheme = ColorScheme::Dark;
		}

		Some(viewport)
	}
}
