//! バックグラウンド処理の条件にする、通信と電源の状態をカーネルのファイルから読む。

use std::fs;
use std::path::Path;

use ruvo_desktop::Conditions;

/// 予約のスレッドが使う調べ方を返す。
pub fn conditions() -> Conditions {
	Conditions {
		online,
		on_power,
		battery,
		low_power,
	}
}

/// 本体の電池の残量と状態。電池がなければ残量は None。
fn battery() -> (Option<f64>, &'static str) {
	let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
		return (None, "unknown");
	};

	for entry in entries.flatten() {
		let path = entry.path();

		if read(&path, "type") != "Battery" || read(&path, "scope") == "Device" {
			continue;
		}

		let level = read(&path, "capacity")
			.parse::<f64>()
			.ok()
			.map(|percent| (percent / 100.0).clamp(0.0, 1.0));
		let state = match read(&path, "status").as_str() {
			"Charging" => "charging",
			"Full" => "full",
			"Discharging" | "Not charging" => "unplugged",
			_ => "unknown",
		};

		return (level, state);
	}

	(None, "unknown")
}

/// ファームウェアの電力の方針が省電力か。分からなければ false。
fn low_power() -> bool {
	fs::read_to_string("/sys/firmware/acpi/platform_profile")
		.is_ok_and(|profile| profile.trim() == "low-power")
}

/// 外へ出る標準の経路があるか。通信はしない。
fn online() -> bool {
	let ipv4 = fs::read_to_string("/proc/net/route").unwrap_or_default();
	let ipv6 = fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();

	// IPv4 は 2 列目が宛先、IPv6 は 1 列目が宛先、2 列目が長さ、最後の列が装置の名前。
	ipv4.lines()
		.any(|line| line.split_whitespace().nth(1) == Some("00000000"))
		|| ipv6.lines().any(|line| {
			let fields: Vec<&str> = line.split_whitespace().collect();

			fields.len() > 2
				&& fields[0].bytes().all(|digit| digit == b'0')
				&& fields[1] == "00"
				&& fields.last() != Some(&"lo")
		})
}

/// 本体の電池が減っていなければ、電源につながっているとみなす。電池のない PC も同じ。
fn on_power() -> bool {
	let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
		return true;
	};

	!entries.flatten().any(|entry| {
		let path = entry.path();

		// scope が Device のものは、マウスなどの電池。
		read(&path, "type") == "Battery"
			&& read(&path, "scope") != "Device"
			&& read(&path, "status") == "Discharging"
	})
}

/// 項目を一つ読む。なければ空。
fn read(folder: &Path, name: &str) -> String {
	fs::read_to_string(folder.join(name))
		.unwrap_or_default()
		.trim()
		.to_owned()
}
