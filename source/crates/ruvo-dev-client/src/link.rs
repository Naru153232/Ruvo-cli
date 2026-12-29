//! 開発サーバーとの WebSocket 接続を担当する。
//!
//! 主な機能
//! - 専用スレッドでの送受信（メインスレッドを止めない）
//! - 切断後の自動再接続
//! - アプリの一時停止に合わせた切断と、復帰時の再接続
//!
//! iOS と Android は背面へ回ったアプリのソケットを予告なく無効にする。そのため背面では自分から閉じ、
//! 復帰時につなぎ直す。サーバーは接続のたびに全件を送るので、背面にいた間の変更も届く。

use ruvo_protocol::msg;
use std::cell::Cell;
use std::io::{self, ErrorKind};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use ruvo_protocol::EngineMessage;
use tungstenite::client::client_with_config;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::config::DevConfig;

/// 1回の更新の上限。画像とフォントをまとめて受け取れる大きさにする。
const MAX_UPDATE: usize = 512 << 20;
/// 接続と最初のやり取りに許す時間。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// 受信時はいつでもすぐ起きる。更新直後だけ UI からの返信を短い間隔で確認する。
const IDLE_INTERVAL: Duration = Duration::from_millis(40);
const ACTIVE_INTERVAL: Duration = Duration::from_millis(2);
const RESPONSE_WINDOW: Duration = Duration::from_millis(80);
/// 再接続までの待ち時間の初期値と上限。
const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(4);

/// 接続側から伝える出来事。接続用のスレッドで渡される。
#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
	/// `hello` を送り終えた。
	Connected,
	/// サーバーから届いた JSON。
	Message(String),
	/// 切れた、またはつながらなかった。続けて失敗しても 1 回だけ伝える。
	Disconnected(String),
}

/// メインスレッドから接続用のスレッドへの指示。
enum Command {
	Send(String),
	Pause,
	Resume,
}

/// 開発サーバーとの接続。破棄すると接続を閉じ、スレッドも終わる。
pub struct DevLink {
	commands: Sender<Command>,
	/// UI スレッドが適用を終え、まだ描画先へ提出していない最新の版。
	pending_frame: Cell<Option<u64>>,
	/// `hello` を送り終え、まだ切れていないか。
	is_connected: Arc<AtomicBool>,
}

/// 1 回の接続が終わった理由。
enum Ended {
	Lost(String),
	Paused,
	Dropped,
}

impl DevLink {
	/// 接続用のスレッドを始める。`on_event` はそのスレッドから呼ばれる。
	pub fn start(
		config: DevConfig,
		platform: &'static str,
		on_event: impl Fn(LinkEvent) + Send + 'static,
	) -> io::Result<Self> {
		let (commands, receiver) = mpsc::channel();
		let is_connected = Arc::new(AtomicBool::new(false));
		let connected = is_connected.clone();

		thread::Builder::new()
			.name("ruvo-dev-link".into())
			.spawn(move || run(&config, platform, &receiver, &connected, &on_event))?;
		Ok(Self {
			commands,
			pending_frame: Cell::new(None),
			is_connected,
		})
	}

	/// つながっているかを返す。送ったものを開発サーバーが表示するなら、ホストは重ねて表示しない。
	pub fn is_connected(&self) -> bool {
		self.is_connected.load(Ordering::Relaxed)
	}

	/// メッセージを送る。切断中のものは捨てる（再接続時に全件が届き直すため）。
	pub fn send(&self, message: &EngineMessage) {
		if let EngineMessage::Applied { rev, .. } = message {
			self.pending_frame.set(Some(*rev));
		}

		let _ = self.commands.send(Command::Send(message.to_json()));
	}

	/// 描画先が受け取ったフレームの版を一度だけ知らせる。複数の更新は一枚にまとまる。
	pub fn presented(&self) {
		if let Some(rev) = self.pending_frame.take() {
			self.send(&EngineMessage::Presented { rev });
		}
	}

	/// 接続を閉じ、`resume` まで再接続しない。
	pub fn pause(&self) {
		self.pending_frame.set(None);
		let _ = self.commands.send(Command::Pause);
	}

	/// 接続を再開する。
	pub fn resume(&self) {
		let _ = self.commands.send(Command::Resume);
	}
}

/// 接続、切断、再接続を、[`DevLink`] が破棄されるまで繰り返す。
fn run(
	config: &DevConfig,
	platform: &str,
	commands: &Receiver<Command>,
	is_connected: &AtomicBool,
	on_event: &impl Fn(LinkEvent),
) {
	let mut retry = RETRY_MIN;
	let mut reported = false;

	loop {
		let ended = match connect(config, platform) {
			Ok(mut socket) => {
				(retry, reported) = (RETRY_MIN, false);
				is_connected.store(true, Ordering::Relaxed);
				on_event(LinkEvent::Connected);
				let ended = serve(&mut socket, commands, on_event);

				is_connected.store(false, Ordering::Relaxed);
				ended
			}
			Err(reason) => Ended::Lost(reason),
		};
		let alive = match ended {
			Ended::Dropped => false,
			Ended::Paused => wait_resume(commands),
			Ended::Lost(reason) => {
				if !reported {
					on_event(LinkEvent::Disconnected(reason));
					reported = true;
				}

				let alive = wait_retry(commands, retry);

				retry = (retry * 2).min(RETRY_MAX);
				alive
			}
		};

		if !alive {
			return;
		}
	}
}

/// サーバーにつなぎ、`hello` を送る。
fn connect(config: &DevConfig, platform: &str) -> Result<WebSocket<TcpStream>, String> {
	let text = |e: io::Error| e.to_string();
	let mut last = msg!("dev.not_found").to_owned();

	// localhost は IPv6 と IPv4 の両方になり得るので、つながるものを順に探す。
	for address in config.authority.to_socket_addrs().map_err(text)? {
		let stream = match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
			Ok(stream) => stream,
			Err(e) => {
				last = e.to_string();
				continue;
			}
		};

		stream.set_nodelay(true).map_err(text)?;
		stream
			.set_read_timeout(Some(CONNECT_TIMEOUT))
			.map_err(text)?;
		stream
			.set_write_timeout(Some(CONNECT_TIMEOUT))
			.map_err(text)?;
		let url = format!("ws://{}/", config.authority);
		let limits = WebSocketConfig::default()
			.max_message_size(Some(MAX_UPDATE))
			.max_frame_size(Some(MAX_UPDATE));
		let (mut socket, _) =
			client_with_config(url, stream, Some(limits)).map_err(|e| e.to_string())?;
		let hello = EngineMessage::hello(&*config.token, platform).to_json();

		socket
			.send(Message::text(hello))
			.map_err(|e| e.to_string())?;
		socket
			.get_ref()
			.set_read_timeout(Some(IDLE_INTERVAL))
			.map_err(text)?;
		return Ok(socket);
	}

	Err(last)
}

/// つながっている間の送受信。
fn serve(
	socket: &mut WebSocket<TcpStream>,
	commands: &Receiver<Command>,
	on_event: &impl Fn(LinkEvent),
) -> Ended {
	let mut last_update: Option<Instant> = None;
	let mut interval = IDLE_INTERVAL;

	loop {
		match commands.try_recv() {
			Ok(Command::Send(json)) => {
				if let Err(e) = socket.send(Message::text(json)) {
					return Ended::Lost(e.to_string());
				}

				continue;
			}
			Ok(Command::Resume) | Err(TryRecvError::Empty) => {}
			Ok(Command::Pause) => {
				close(socket);
				return Ended::Paused;
			}
			Err(TryRecvError::Disconnected) => {
				close(socket);
				return Ended::Dropped;
			}
		}

		let desired = if last_update.is_some_and(|time| time.elapsed() < RESPONSE_WINDOW) {
			ACTIVE_INTERVAL
		} else {
			IDLE_INTERVAL
		};

		if interval != desired {
			if let Err(e) = socket.get_ref().set_read_timeout(Some(desired)) {
				return Ended::Lost(e.to_string());
			}

			interval = desired;
		}

		match socket.read() {
			Ok(Message::Text(text)) => {
				last_update = Some(Instant::now());
				on_event(LinkEvent::Message(text.to_string()));
			}
			Ok(_) => {}
			Err(tungstenite::Error::Io(e))
				if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
			Err(e) => return Ended::Lost(e.to_string()),
		}
	}
}

/// 閉じることを相手に伝える。相手の返事は待たない。
fn close(socket: &mut WebSocket<TcpStream>) {
	let _ = socket.close(None);
	let _ = socket.flush();
}

/// 再開の指示を待つ。[`DevLink`] が破棄されたら false を返す。
fn wait_resume(commands: &Receiver<Command>) -> bool {
	loop {
		match commands.recv() {
			Ok(Command::Resume) => return true,
			Ok(_) => {}
			Err(_) => return false,
		}
	}
}

/// 次の接続まで待つ。待っている間の一時停止と再開にも従う。破棄されたら false を返す。
fn wait_retry(commands: &Receiver<Command>, delay: Duration) -> bool {
	let deadline = std::time::Instant::now() + delay;

	loop {
		let left = deadline.saturating_duration_since(std::time::Instant::now());

		match commands.recv_timeout(left) {
			Ok(Command::Send(_)) => {}
			// 復帰した直後は待たずにつなぐ。
			Ok(Command::Resume) | Err(RecvTimeoutError::Timeout) => return true,
			Ok(Command::Pause) => return wait_resume(commands),
			Err(RecvTimeoutError::Disconnected) => return false,
		}
	}
}
