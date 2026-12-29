//! UIKit が認識した端からの移動を、指を離したときに戻る操作として確定する。

/// 横移動が十分なとき、または短く速いフリックのときだけ確定する。
/// 座標はポイント、速度は毎秒のポイント。右端からは左右を逆にして比較する。
pub fn completed(width: f64, right: bool, dx: f64, dy: f64, velocity: f64) -> bool {
	if width <= 0.0 || ![width, dx, dy, velocity].iter().all(|n| n.is_finite()) {
		return false;
	}

	let (distance, speed) = if right {
		(-dx, -velocity)
	} else {
		(dx, velocity)
	};

	if distance <= dy.abs() || speed < -120.0 {
		return false;
	}

	distance >= (width * 0.32).clamp(52.0, 144.0) || (distance >= 36.0 && speed >= 720.0)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 画面の大きさと文字方向に合わせ、縦スクロールや逆向きには反応しない。
	#[test]
	fn horizontal_and_inward() {
		for (right, sign) in [(false, 1.0), (true, -1.0)] {
			assert!(completed(390.0, right, 145.0 * sign, 12.0, 0.0));
			assert!(completed(1024.0, right, 150.0 * sign, 0.0, 0.0));
			assert!(!completed(390.0, right, -180.0 * sign, 0.0, 0.0));
			assert!(!completed(390.0, right, 160.0 * sign, -170.0, 0.0));
		}
	}

	/// 小さな揺れ、引き返し、寸法が決まる前や無効な値では画面を変えない。
	#[test]
	fn release_intent() {
		assert!(!completed(390.0, false, 30.0, 0.0, 1100.0));
		assert!(!completed(390.0, false, 60.0, 0.0, 0.0));
		assert!(completed(390.0, false, 60.0, 0.0, 900.0));
		assert!(!completed(390.0, false, 250.0, 0.0, -540.0));
		assert!(!completed(0.0, false, 160.0, 0.0, 0.0));
		assert!(!completed(390.0, false, 160.0, f64::NAN, 0.0));
	}
}
