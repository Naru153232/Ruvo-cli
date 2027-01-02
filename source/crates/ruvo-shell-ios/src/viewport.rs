//! 画面の大きさと、キーボードに隠れる範囲の計算を担当する。
//!
//! 主な機能
//! - 画面端に付いたソフトウェアキーボードが隠す高さの計算
//!
//! 単位はすべて pt。UIKit に依存しないため、どの OS でもテストできる。

/// ビューの座標系で表した矩形。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
	pub x: f64,
	pub y: f64,
	pub width: f64,
	pub height: f64,
}

/// 計算誤差とみなす差。
const TOLERANCE: f64 = 1.0;

/// 位置か寸法を UIKit へ設定し直す必要があるかを判定する。
/// 3 倍画面では、同じ画素数の両端を f32 の pt で引くだけで微小な差が生じる。
pub fn control_changed(before: (f64, f64), after: (f64, f64)) -> bool {
	const EPSILON: f64 = 0.001;

	(before.0 - after.0).abs() > EPSILON || (before.1 - after.1).abs() > EPSILON
}

/// キーボードがビューの下端から隠す高さを返す。
///
/// iPad の浮いたキーボードや分割キーボードは画面端に付かず、内容をずらす必要がないため 0。
/// 物理キーボード使用時に出る細い候補バーは、画面端に付くので高さに含める。
pub fn keyboard_height(view: Rect, keyboard: Rect) -> f64 {
	let view_bottom = view.y + view.height;
	let reaches_bottom = keyboard.y + keyboard.height >= view_bottom - TOLERANCE;
	let covers_width = keyboard.x <= view.x + TOLERANCE
		&& keyboard.x + keyboard.width >= view.x + view.width - TOLERANCE;

	if keyboard.height <= 0.0 || !reaches_bottom || !covers_width {
		return 0.0;
	}

	(view_bottom - keyboard.y).clamp(0.0, view.height)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 3 倍画面で輪がスクロールしても、同じ 648 画素の高さを毎回設定し直さない。
	#[test]
	fn moving_picker_keeps_size_but_tracks_real_changes() {
		let fixed = (400.0, 216.0);

		for top in -648..1200 {
			let top = top as f32;
			let height = (top + 648.0) / 3.0 - top / 3.0;

			assert!(!control_changed(fixed, (400.0, f64::from(height))));
		}

		assert!(control_changed(fixed, (400.0, 216.0 + 1.0 / 3.0)));
		assert!(control_changed(fixed, (399.5, 216.0)));
		assert!(control_changed((0.0, 0.0), (0.0, -1.0 / 3.0)));
	}

	const VIEW: Rect = Rect {
		x: 0.0,
		y: 0.0,
		width: 390.0,
		height: 844.0,
	};

	/// 画面下端のキーボードは、その高さを返す。
	#[test]
	fn docked() {
		let keyboard = Rect {
			x: 0.0,
			y: 508.0,
			width: 390.0,
			height: 336.0,
		};

		assert_eq!(keyboard_height(VIEW, keyboard), 336.0);
	}

	/// 閉じるときの、画面の外へ出た矩形は 0 になる。
	#[test]
	fn hidden() {
		let keyboard = Rect {
			x: 0.0,
			y: 844.0,
			width: 390.0,
			height: 336.0,
		};

		assert_eq!(keyboard_height(VIEW, keyboard), 0.0);
		assert_eq!(keyboard_height(VIEW, Rect::default()), 0.0);
	}

	/// 浮いたキーボードでは内容をずらさない。
	#[test]
	fn floating() {
		let keyboard = Rect {
			x: 40.0,
			y: 500.0,
			width: 320.0,
			height: 260.0,
		};

		assert_eq!(keyboard_height(VIEW, keyboard), 0.0);
	}

	/// 画面を分割した iPad で、キーボードがビューより広くても正しく測る。
	#[test]
	fn wider_than_view() {
		let keyboard = Rect {
			x: -400.0,
			y: 600.0,
			width: 1000.0,
			height: 400.0,
		};

		assert_eq!(keyboard_height(VIEW, keyboard), 244.0);
	}
}
