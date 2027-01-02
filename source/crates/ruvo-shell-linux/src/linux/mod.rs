//! Wayland と X11 のウィンドウの上で Engine を動かす。
//!
//! 主な機能
//! - イベントループの開始
//! - ウィンドウに依存する各モジュールの取りまとめ
//!
//! ウィンドウ、Engine、JS はすべてメインスレッドで動く。開発サーバーとの通信、読み上げ、
//! デスクトップの設定の監視だけが別のスレッドにあり、[`Signal`] を送ってイベントループを起こす。

use ruvo_platform::msg;
mod accessibility;
mod app;
mod canvas;
mod clock;
mod ime;
mod input;
mod keyboard;
mod keys;
mod os;
#[cfg(feature = "images")]
mod picture;
#[cfg(feature = "native")]
mod power;
mod pressure;
mod requests;
mod screen;
mod settings;
mod status;
#[cfg(feature = "media")]
mod video;
#[cfg(feature = "media")]
mod video_gst;
#[cfg(feature = "video")]
mod video_picture;
#[cfg(feature = "media")]
mod video_pipeline;

use std::process::ExitCode;

use winit::event_loop::EventLoop;

use app::App;
use settings::Settings;

/// ほかのスレッドから、画面のスレッドに届けるもの。
pub enum Signal {
	/// 開発サーバーから何か届いた。
	#[cfg(feature = "development")]
	Link,
	/// アプリの C++ のコードか、バックグラウンド処理から何か届いた。
	#[cfg(feature = "native")]
	Native,
	/// 支援技術からの問い合わせか操作。
	Accessibility(accesskit_winit::Event),
	/// デスクトップの設定を読んだか、設定が変わった。
	Settings(Settings),
	/// メモリが足りない。
	MemoryWarning,
}

impl From<accesskit_winit::Event> for Signal {
	/// AccessKit が送る形に合わせる。
	fn from(event: accesskit_winit::Event) -> Self {
		Self::Accessibility(event)
	}
}

/// アプリを起動し、ウィンドウが閉じるまで動かす。
pub fn run() -> ExitCode {
	match start() {
		Ok(()) => ExitCode::SUCCESS,
		Err(message) => {
			eprintln!("[error] {message}");
			ExitCode::FAILURE
		}
	}
}

/// イベントループを作り、アプリを渡す。
fn start() -> Result<(), String> {
	let events = EventLoop::<Signal>::with_user_event()
		.build()
		.map_err(|error| msg!("screen.connect", error))?;
	let mut app = App::new(events.create_proxy())?;

	settings::watch(events.create_proxy());
	// run_app から戻るまで持ち、戻ったらスレッドを止める。
	let _pressure = pressure::watch(events.create_proxy());

	#[cfg(feature = "native")]
	{
		let proxy = events.create_proxy();

		ruvo_desktop::set_wake(move || {
			// 画面のスレッドが終わっていれば、捨ててよい。
			let _ = proxy.send_event(Signal::Native);
		});
	}

	events
		.run_app(&mut app)
		.map_err(|error| msg!("loop.stopped", error))?;
	app.finish()
}
