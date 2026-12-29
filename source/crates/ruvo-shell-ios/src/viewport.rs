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
