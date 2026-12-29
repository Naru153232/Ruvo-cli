//! Windows と Linux の `ruvo/system`。電池、省電力、通信の状態を、専用のスレッドで読む。
//!
//! OS の通知は使わず、受け手がいる間だけ 2 秒ごとに読み直し、変わったときに知らせる。
//! 端末とアプリ、明るさ、設定画面、URL、自動スリープは `system` の下の OS ごとの部分が行う。
//! アイコンの切り替えは使えないと答える。

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use ruvo_platform::{DeviceError, NativeCall, ServiceReply};
use serde_json::{Value, json};

use crate::background::Conditions;
use crate::native::{Outcome, deliver};

#[cfg_attr(windows, path = "system/windows.rs")]
#[cfg_attr(not(windows), path = "system/linux.rs")]
mod os;

/// 機能の名前。
pub(crate) const MODULE: &str = "system";
/// 読み直す間隔。
const INTERVAL: Duration = Duration::from_secs(2);

static CONDITIONS: OnceLock<Conditions> = OnceLock::new();
static WORKER: OnceLock<Sender<(u64, NativeCall)>> = OnceLock::new();

/// ホストの OS の調べ方を覚える。
pub(crate) fn set_conditions(conditions: Conditions) {
	let _ = CONDITIONS.set(conditions);
}

/// 呼び出しを読み取りのスレッドに渡す。スレッドは最初の呼び出しで作る。
pub(crate) fn start(token: u64, call: NativeCall) {
	let worker = WORKER.get_or_init(|| {
		let (sender, receiver) = mpsc::channel();

		thread::spawn(move || run(&receiver));
		sender
	});

	if worker.send((token, call)).is_err() {
		deliver(Outcome::Reply(token, Err(DeviceError::Unavailable)));
	}
}

/// 呼び出しを処理し、見ている値があれば間隔ごとに読み直す。
fn run(receiver: &Receiver<(u64, NativeCall)>) {
	// 見ている名前と、最後に送った値。
	let mut watching: BTreeMap<&'static str, Value> = BTreeMap::new();
	let mut awake = os::Awake::default();

	loop {
		let received = if watching.is_empty() {
			receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
		} else {
			receiver.recv_timeout(INTERVAL)
		};

		match received {
			Ok((token, call)) => {
				let result = handle(&call, &mut watching, &mut awake)
					.map(|value| ServiceReply::Json(value.to_string()));

				deliver(Outcome::Reply(token, result));
			}
			Err(RecvTimeoutError::Timeout) => {}
			Err(RecvTimeoutError::Disconnected) => return,
		}

		for (topic, last) in &mut watching {
			if let Some(value) = read(topic)
				&& value != *last
			{
				emit(topic, &value);
				*last = value;
			}
		}
	}
}

/// 続けて届く値として、画面のスレッドに渡す。
fn emit(topic: &str, value: &Value) {
	deliver(Outcome::Event {
		module: MODULE.to_owned(),
		name: topic.to_owned(),
		data: value.to_string(),
	});
}

/// 手続きを一つ実行する。
fn handle(
	call: &NativeCall,
	watching: &mut BTreeMap<&'static str, Value>,
	awake: &mut os::Awake,
) -> Result<Value, DeviceError> {
	let args: Value = serde_json::from_str(&call.args).map_err(|_| DeviceError::Invalid)?;
	let topic = match args["topic"].as_str() {
		Some("battery") => Some("battery"),
		Some("power") => Some("power"),
		Some("connectivity") => Some("connectivity"),
		_ => None,
	};

	match call.method.as_str() {
		"battery" | "power" | "connectivity" => read(&call.method).ok_or(DeviceError::Unavailable),
		"watch" => {
			let topic = topic.ok_or(DeviceError::Unavailable)?;
			let value = read(topic).ok_or(DeviceError::Unavailable)?;

			// 始めた時点の値も送る。
			emit(topic, &value);
			watching.insert(topic, value);
			Ok(Value::Null)
		}
		"unwatch" => {
			if let Some(topic) = topic {
				watching.remove(topic);
			}

			Ok(Value::Null)
		}
		"device" => Ok(os::device()),
		"app" => Ok(app()),
		"brightness" => os::brightness()
			.map(Value::from)
			.ok_or(DeviceError::Unavailable),
		"setBrightness" => {
			let value = args["value"].as_f64().ok_or(DeviceError::Invalid)?;

			os::set_brightness(value.clamp(0.0, 1.0))?;
			Ok(Value::Null)
		}
		"openSettings" => {
			os::open_settings()?;
			Ok(Value::Null)
		}
		"openURL" => {
			let url = args["url"]
				.as_str()
				.filter(|url| allowed(url))
				.ok_or(DeviceError::Invalid)?;

			os::open_url(url)?;
			Ok(Value::Null)
		}
		"setIdleTimer" => {
			awake.set(args["disabled"].as_bool() == Some(true))?;
			Ok(Value::Null)
		}
		_ => Err(DeviceError::Unavailable),
	}
}

/// iOS と同じ種類の URL か。空白と制御文字は受け付けない。
fn allowed(url: &str) -> bool {
	const SCHEMES: [&str; 8] = [
		"https",
		"http",
		"mailto",
		"tel",
		"sms",
		"facetime",
		"maps",
		"itms-apps",
	];

	url.bytes().all(|byte| byte.is_ascii_graphic())
		&& url.split_once(':').is_some_and(|(scheme, rest)| {
			!rest.is_empty() && SCHEMES.iter().any(|name| name.eq_ignore_ascii_case(scheme))
		})
}

/// 配布版は実行ファイルの隣の設定を読む。開発用アプリは実行ファイルの名前だけを返す。
fn app() -> Value {
	let executable = std::env::current_exe().ok();
	let data: Value = executable
		.as_ref()
		.and_then(|path| std::fs::read(path.parent()?.join("resources/application.json")).ok())
		.and_then(|bytes| serde_json::from_slice(&bytes).ok())
		.unwrap_or_default();
	let name = executable
		.as_ref()
		.and_then(|path| path.file_stem())
		.map(|name| name.to_string_lossy().into_owned())
		.unwrap_or_default();
	let version = data["version"].as_str().unwrap_or("");

	// デスクトップにはビルド番号がないので、版と同じにする。
	json!({
		"identifier": data["identifier"].as_str().unwrap_or(&name),
		"version": version,
		"build": version,
	})
}

/// 今の値を SDK の形にする。
fn read(topic: &str) -> Option<Value> {
	let conditions = CONDITIONS.get()?;

	match topic {
		"battery" => {
			let (level, state) = (conditions.battery)();

			Some(json!({ "level": level, "state": state }))
		}
		"power" => Some(json!({
			"lowPowerMode": (conditions.low_power)(),
			"thermalState": "unknown",
		})),
		"connectivity" => Some(json!({
			"connected": (conditions.online)(),
			"expensive": false,
			"constrained": false,
			"interfaces": [],
		})),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// openURL の種類の制限を確かめる。
	#[test]
	fn url_schemes_are_limited() {
		assert!(allowed("https://example.com/"));
		assert!(allowed("MAILTO:a@example.com"));
		assert!(!allowed("file:///etc/passwd"));
		assert!(!allowed("javascript:alert(1)"));
		assert!(!allowed("https://example.com/ a"));
		assert!(!allowed("https:"));
	}
}
