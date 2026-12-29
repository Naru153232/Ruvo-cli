//! 前面で一度だけ求めるおおよその位置。用途に不要な高度や方位は受け取らない。

use crate::DeviceError;

/// OS が返す許可状態。拒否と未選択を区別できない場合は Unknown を使う。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LocationPermission {
	Granted,
	Denied,
	Prompt,
	Unknown,
}

/// アプリに渡せる項目だけを保持する。意図せずログに出さないよう Debug は実装しない。
pub struct LocationFix {
	latitude: f64,
	longitude: f64,
	accuracy: f64,
	timestamp: i64,
}

impl LocationFix {
	/// OS の値を確認し、緯度と経度を SDK と同じ 0.01 度単位に丸めてから保持する。
	pub fn new(
		latitude: f64,
		longitude: f64,
		accuracy: f64,
		timestamp: i64,
	) -> Result<Self, DeviceError> {
		if !(-90.0..=90.0).contains(&latitude)
			|| !(-180.0..=180.0).contains(&longitude)
			|| !(0.0..=41_000_000.0).contains(&accuracy)
			|| !(0..=8_640_000_000_000_000).contains(&timestamp)
		{
			return Err(DeviceError::Io);
		}

		let rounded = |v: f64| (v * 100.0 + 0.5).floor() / 100.0;

		Ok(Self {
			latitude: rounded(latitude),
			longitude: rounded(longitude),
			accuracy,
			timestamp,
		})
	}

	/// 値を消費して緯度、経度、水平精度（m）、取得時刻（Unix ミリ秒）を返す。
	pub fn into_parts(self) -> (f64, f64, f64, i64) {
		(self.latitude, self.longitude, self.accuracy, self.timestamp)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 境界上の値は有効。非有限値や範囲外の数値を JS に運ばない。
	#[test]
	fn bounds_and_rounding() {
		assert!(LocationFix::new(-90.0, 180.0, 0.0, 0).is_ok());
		assert!(LocationFix::new(90.0, -180.0, 0.0, 0).is_ok());

		for (lat, lon, accuracy, timestamp) in [
			(90.01, 0.0, 0.0, 0),
			(0.0, -181.0, 0.0, 0),
			(f64::NAN, 0.0, 0.0, 0),
			(0.0, f64::INFINITY, 0.0, 0),
			(0.0, 0.0, -1.0, 0),
			(0.0, 0.0, f64::NAN, 0),
			(0.0, 0.0, 0.0, -1),
			(0.0, 0.0, 0.0, i64::MAX),
		] {
			assert!(LocationFix::new(lat, lon, accuracy, timestamp).is_err());
		}

		let fix = LocationFix::new(-3.125, 22.456, 345.0, 123).unwrap();

		assert_eq!(fix.into_parts(), (-3.12, 22.46, 345.0, 123));
	}
}
