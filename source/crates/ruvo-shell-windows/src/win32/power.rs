//! バックグラウンド処理の条件にする、通信と電源の状態を調べる。

use ruvo_desktop::Conditions;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

/// 電源につながっていないことを示す ACLineStatus の値。
const OFFLINE: u8 = 0;

// SAFETY: wininet.h の宣言と同じ形。windows クレートの機能を増やさず、この一つだけを使う。
#[link(name = "wininet")]
unsafe extern "system" {
	fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
}

/// 予約のスレッドが使う調べ方を返す。
pub fn conditions() -> Conditions {
	Conditions {
		online,
		on_power,
		battery,
		low_power,
	}
}

/// 電池の残量と状態。電池がなければ残量は None。
fn battery() -> (Option<f64>, &'static str) {
	let mut status = SYSTEM_POWER_STATUS::default();

	// SAFETY: 書き込み先は、呼び出しの間有効な SYSTEM_POWER_STATUS である。
	if unsafe { GetSystemPowerStatus(&mut status) }.is_err() || status.BatteryFlag & 128 != 0 {
		return (None, "unknown");
	}

	let level =
		(status.BatteryLifePercent <= 100).then(|| f64::from(status.BatteryLifePercent) / 100.0);
	let state = if status.BatteryFlag & 8 != 0 {
		"charging"
	} else if status.ACLineStatus == OFFLINE {
		"unplugged"
	} else if status.BatteryLifePercent == 100 {
		"full"
	} else {
		"unknown"
	};

	(level, state)
}

/// バッテリー節約機能が有効か。
fn low_power() -> bool {
	let mut status = SYSTEM_POWER_STATUS::default();

	// SAFETY: 書き込み先は、呼び出しの間有効な SYSTEM_POWER_STATUS である。
	unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag == 1
}

/// ネットワークへの接続があるか。通信はしない。
fn online() -> bool {
	let mut flags = 0;

	// SAFETY: 書き込み先は呼び出しの間有効で、予約の値には 0 を渡す決まりである。
	unsafe { InternetGetConnectedState(&mut flags, 0) != 0 }
}

/// 状態を読めないときと、電池のない PC では、つながっているとみなす。
fn on_power() -> bool {
	let mut status = SYSTEM_POWER_STATUS::default();

	// SAFETY: 書き込み先は、呼び出しの間有効な SYSTEM_POWER_STATUS である。
	let read = unsafe { GetSystemPowerStatus(&mut status) };

	read.is_err() || status.ACLineStatus != OFFLINE
}
