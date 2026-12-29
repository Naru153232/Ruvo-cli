//! デスクトップの表示の設定を読み、変化を知らせる。
//!
//! 主な機能
//! - 配色、コントラスト、動きを減らす設定、文字の大きさの読み取り
//! - 設定が変わったときの読み直し
//!
//! デスクトップごとの違いは XDG Desktop Portal が吸収する。GNOME だけが持つ設定も同じ窓口で読む。
//! ポータルのない環境では、標準の設定のまま動く。

use ruvo_platform::msg;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

use ruvo_platform::{ColorScheme, Viewport};
use winit::event_loop::EventLoopProxy;

use super::Signal;

/// 各デスクトップに共通の設定。
const APPEARANCE: &str = "org.freedesktop.appearance";
/// GNOME の設定。
const GNOME: &str = "org.gnome.desktop.interface";

/// 表示の設定。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
	dark: bool,
	high_contrast: bool,
	reduced_motion: bool,
	font_scale: f32,
}

impl Default for Settings {
	/// ポータルのない環境で使う値を返す。
	fn default() -> Self {
		Self {
			dark: false,
			high_contrast: false,
			reduced_motion: false,
			font_scale: 1.0,
		}
	}
}

impl Settings {
	/// 画面の状態に反映する。
	pub fn apply(&self, viewport: &mut Viewport) {
		viewport.color_scheme = if self.dark {
			ColorScheme::Dark
		} else {
			ColorScheme::Light
		};
		viewport.high_contrast = self.high_contrast;
		viewport.reduced_motion = self.reduced_motion;
		viewport.font_scale = self.font_scale;
	}

	/// 今の設定を読む。答えのない項目は標準の値にする。
	fn read(portal: &Proxy<'_>) -> Self {
		let appearance = |key| read_value::<u32>(portal, APPEARANCE, key) == Some(1);
		let animations = read_value::<bool>(portal, GNOME, "enable-animations");
		let scale = read_value::<f64>(portal, GNOME, "text-scaling-factor");

		Self {
			dark: appearance("color-scheme"),
			high_contrast: appearance("contrast"),
			reduced_motion: appearance("reduced-motion") || animations == Some(false),
			font_scale: scale.map_or(1.0, |scale| scale as f32),
		}
	}
}

/// 別のスレッドで設定を読み、変わるたびに画面のスレッドへ送る。
///
/// ポータルの起動を待つことがあるので、画面のスレッドでは読まない。
pub fn watch(proxy: EventLoopProxy<Signal>) {
	let started = std::thread::Builder::new()
		.name("ruvo-settings".into())
		.spawn(move || {
			if let Err(error) = run(&proxy) {
				eprintln!("[warn] {}", msg!("settings.read", error));
			}
		});

	if let Err(error) = started {
		eprintln!("[warn] {}", msg!("settings.watch", error));
	}
}

/// 設定を送り、変化を待ち続ける。画面のスレッドが終わっていれば戻る。
fn run(proxy: &EventLoopProxy<Signal>) -> zbus::Result<()> {
	let connection = Connection::session()?;
	let portal = Proxy::new(
		&connection,
		"org.freedesktop.portal.Desktop",
		"/org/freedesktop/portal/desktop",
		"org.freedesktop.portal.Settings",
	)?;
	// 読んでいる間の変化を逃さないように、先に待ち始める。
	let changes = portal.receive_signal("SettingChanged")?;
	let mut last = Settings::read(&portal);

	if proxy.send_event(Signal::Settings(last)).is_err() {
		return Ok(());
	}

	for message in changes {
		let body = message.body();
		let changed = body.deserialize::<(String, String, OwnedValue)>();
		let relevant = changed.is_ok_and(|(group, _, _)| group == APPEARANCE || group == GNOME);

		if !relevant {
			continue;
		}

		let settings = Settings::read(&portal);

		if settings == last {
			continue;
		}

		last = settings;

		if proxy.send_event(Signal::Settings(settings)).is_err() {
			break;
		}
	}

	Ok(())
}

/// 設定を1つ読む。ない項目や、違う型の値は `None`。
fn read_value<T: TryFrom<OwnedValue>>(portal: &Proxy<'_>, group: &str, key: &str) -> Option<T> {
	let value: OwnedValue = portal.call("Read", &(group, key)).ok()?;
	// ポータルの Read は、値を二重に包んで返す。
	let inner = match &*value {
		Value::Value(inner) => Some(inner.try_to_owned().ok()?),
		_ => None,
	};

	T::try_from(inner.unwrap_or(value)).ok()
}
