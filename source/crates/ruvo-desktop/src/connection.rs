//! 開発サーバーとの接続を、画面のスレッドから使えるようにする。
//!
//! 主な機能
//! - 通信用のスレッドで受け取った出来事の受け渡し
//! - 届いたことを、ウィンドウのイベントループに知らせる
//!
//! 配布版には含めない。

use ruvo_platform::msg;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};

use ruvo_dev_client::{DevConfig, DevLink, LinkEvent};

/// 開発サーバーとの接続。破棄すると通信も終わる。
pub struct Connection {
	link: Rc<DevLink>,
	events: Receiver<LinkEvent>,
}

impl Connection {
	/// CLI が渡す環境変数の接続先につなぐ。
	///
	/// `wake` は通信用のスレッドから呼ばれる。イベントループを起こすだけにし、届いた内容は
	/// 画面のスレッドで [`Self::take_event`] から取り出す。
	pub fn start(platform: &'static str, wake: impl Fn() + Send + 'static) -> Result<Self, String> {
		let config = DevConfig::from_env().map_err(|error| error.to_string())?;
		let (sender, events) = mpsc::channel();
		let link = DevLink::start(config, platform, move |event| {
			// 受け取る側が終わっていれば、捨ててよい。
			if sender.send(event).is_ok() {
				wake();
			}
		})
		.map_err(|error| msg!("net.start", error))?;

		Ok(Self {
			link: Rc::new(link),
			events,
		})
	}

	/// Engine の返事を送るために渡す。
	pub fn link(&self) -> Rc<DevLink> {
		self.link.clone()
	}

	/// エラーの画面の「再読み込み」を開発サーバーに伝える。
	pub fn request_reload(&self) {
		self.link.send(&ruvo_protocol::EngineMessage::Reload);
	}

	/// 届いた出来事を1つ取り出す。待たない。
	pub fn take_event(&self) -> Option<LinkEvent> {
		self.events.try_recv().ok()
	}

	/// 描いた画面を表示し終えたことを、開発サーバーに知らせる。
	pub fn presented(&self) {
		self.link.presented();
	}
}
