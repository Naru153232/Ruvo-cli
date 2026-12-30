//! WebSocket の接続を、一件ずつ返す依頼に直す。
//!
//! 接続ごとに一つのスレッドを使う。届いた出来事はためておき、受信の依頼に一件ずつ返す。
//! 送受信の中身は記録しない。

use std::collections::{BTreeMap, VecDeque};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use ruvo_platform::{
	DeviceError, SOCKET_LIMIT, SOCKET_MESSAGE_BYTES, ServiceReply, ServiceRequest, SocketOp,
};
use serde_json::{Value, json};
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Error, Message, WebSocket};

/// 依頼の結果。
pub type Reply = Result<ServiceReply, DeviceError>;

/// 結果を画面のスレッドに渡す手続き。どのスレッドから呼んでもよいものを渡す。
type Deliver = Box<dyn FnOnce(Reply) + Send>;

/// 受け取られていない受信と、送り終えていない文字列の上限。
const QUEUE_ITEMS: usize = 64;
const QUEUE_BYTES: usize = 4 * 1024 * 1024;
/// 接続と開始の応答を待つ時間。
const CONNECT: Duration = Duration::from_secs(15);
/// 読み取りを区切り、送信と終了を確かめる間隔。
const TICK: Duration = Duration::from_millis(30);
/// 受信の依頼がこの時間なければ、画面がなくなったとみなして閉じる。
const ABANDONED: Duration = Duration::from_secs(30);
/// 閉じる合図を送ってから、相手の返事を待つ時間。
const CLOSING: Duration = Duration::from_secs(3);

/// 画面の番号と、アプリが付けた接続の番号。
type Key = (u64, u32);

enum Command {
	Text(String),
	Close(u16),
}

struct Socket {
	/// 同じ番号で作り直した接続を、古いスレッドが触らないようにする。
	generation: u64,
	commands: VecDeque<Command>,
	command_bytes: usize,
	events: VecDeque<Value>,
	event_bytes: usize,
	waiter: Option<(u64, Deliver)>,
	idle_since: Instant,
	/// 閉じた出来事をためた後は、何も受け付けない。
	finished: bool,
}

#[derive(Default)]
struct Sockets {
	last_generation: u64,
	open: BTreeMap<Key, Socket>,
}

/// 開いている接続の一覧。
fn sockets() -> MutexGuard<'static, Sockets> {
	static SOCKETS: OnceLock<Mutex<Sockets>> = OnceLock::new();

	SOCKETS
		.get_or_init(Mutex::default)
		.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 一つの Engine が開いた全接続の所有者。ホストを破棄すると受信待ちも外す。
pub struct Session(u64);

impl Session {
	/// 最初の依頼の上位 32 ビットで所有者を決める。Engine ごとに一つだけ作る。
	pub fn for_request(token: u64) -> Self {
		Self(token >> 32)
	}
}

impl Drop for Session {
	/// 一覧から外れた接続は通信スレッドが次の読み取りの区切りで閉じる。
	fn drop(&mut self) {
		let mut waiting = Vec::new();

		sockets().open.retain(|&(session, _), item| {
			if session != self.0 {
				return true;
			}

			waiting.extend(item.waiter.take());
			false
		});
		// 受信の宛先は JNI の強参照などを持つ。解放は必ずロックの外で行う。
		drop(waiting);
	}
}

/// 依頼を一件始める。`token` は Engine が付けた番号で、上位 32 ビットが画面を表す。
///
/// `deliver` はこの関数の中や別のスレッドから一度だけ呼ぶ。中止した受信では呼ばない。
pub fn start(
	token: u64,
	op: SocketOp,
	deliver: impl FnOnce(Reply) + Send + 'static,
) -> Result<(), DeviceError> {
	let request = ServiceRequest::Socket(op);

	// 試験では、手元の平文のサーバーにつなぐ。
	if !cfg!(test) {
		request.validate()?;
	}

	let ServiceRequest::Socket(op) = request else {
		return Err(DeviceError::Invalid);
	};
	let session = token >> 32;
	let deliver: Deliver = Box::new(deliver);

	match op {
		SocketOp::Open { socket, url } => {
			open((session, socket), url)?;
			deliver(Ok(ServiceReply::Done));
		}
		SocketOp::Send { socket, data } => {
			{
				let mut sockets = sockets();
				let item = sockets
					.open
					.get_mut(&(session, socket))
					.filter(|item| !item.finished)
					.ok_or(DeviceError::Unavailable)?;

				if item.commands.len() >= QUEUE_ITEMS
					|| item.command_bytes + data.len() > QUEUE_BYTES
				{
					return Err(DeviceError::Busy);
				}

				item.command_bytes += data.len();
				item.commands.push_back(Command::Text(data));
			}

			deliver(Ok(ServiceReply::Done));
		}
		SocketOp::Receive { socket } => receive((session, socket), token, deliver)?,
		SocketOp::Close { socket, code } => {
			if let Some(item) = sockets().open.get_mut(&(session, socket)) {
				item.commands.push_back(Command::Close(code));
			}

			deliver(Ok(ServiceReply::Done));
		}
	}

	Ok(())
}

/// 待っている受信を取り消す。接続は閉じない。
pub fn cancel(token: u64) {
	let mut dropped = None;

	for item in sockets().open.values_mut() {
		if item
			.waiter
			.as_ref()
			.is_some_and(|(other, _)| *other == token)
		{
			dropped = item.waiter.take();
			item.idle_since = Instant::now();
		}
	}

	// ロックを外してから捨てる。
	drop(dropped);
}

/// 接続の枠を用意してスレッドを始める。同じ番号の接続は置き換える。
fn open(key: Key, url: String) -> Result<(), DeviceError> {
	let mut removed = Vec::new();
	let generation = {
		let mut sockets = sockets();

		removed.extend(sockets.open.remove(&key));

		if sockets.open.len() >= SOCKET_LIMIT {
			// 作り直す前の画面の接続は、使う人がいないので譲る。
			let old = sockets
				.open
				.keys()
				.find(|(session, _)| *session != key.0)
				.copied()
				.ok_or(DeviceError::Busy)?;

			removed.extend(sockets.open.remove(&old));
		}

		sockets.last_generation += 1;

		let generation = sockets.last_generation;

		sockets.open.insert(
			key,
			Socket {
				generation,
				commands: VecDeque::new(),
				command_bytes: 0,
				events: VecDeque::new(),
				event_bytes: 0,
				waiter: None,
				idle_since: Instant::now(),
				finished: false,
			},
		);
		generation
	};

	drop(removed);

	thread::Builder::new()
		.name("ruvo-websocket".to_owned())
		.spawn(move || run(key, generation, &url))
		.map(|_| ())
		.map_err(|_| {
			sockets().open.remove(&key);
			DeviceError::Io
		})
}

/// ためた出来事があれば返し、なければ届くまで待つ。
fn receive(key: Key, token: u64, deliver: Deliver) -> Result<(), DeviceError> {
	let event = {
		let mut sockets = sockets();
		let item = sockets.open.get_mut(&key).ok_or(DeviceError::Unavailable)?;

		if item.waiter.is_some() {
			return Err(DeviceError::Busy);
		}

		let Some(event) = item.events.pop_front() else {
			item.waiter = Some((token, deliver));
			return Ok(());
		};

		item.event_bytes = item.event_bytes.saturating_sub(size(&event));
		item.idle_since = Instant::now();

		if item.finished && item.events.is_empty() {
			sockets.open.remove(&key);
		}

		event
	};

	deliver(Ok(ServiceReply::Json(event.to_string())));
	Ok(())
}

/// 出来事の文字列の大きさ。
fn size(event: &Value) -> usize {
	event
		.get("data")
		.and_then(Value::as_str)
		.map_or(0, str::len)
}

/// 出来事を渡すかためる。あふれたら古い分を捨てず、接続を失敗にする。
///
/// 接続が置き換えられたか、失敗にした場合は false。
fn push(key: Key, generation: u64, event: Value, last: bool) -> bool {
	let (deliver, event, keep) = {
		let mut sockets = sockets();
		let Some(item) = sockets
			.open
			.get_mut(&key)
			.filter(|item| item.generation == generation)
		else {
			return false;
		};

		item.finished |= last;

		if let Some((_, deliver)) = item.waiter.take() {
			item.idle_since = Instant::now();

			if item.finished && item.events.is_empty() {
				sockets.open.remove(&key);
			}

			(deliver, event, true)
		} else {
			let overflow =
				item.events.len() >= QUEUE_ITEMS || item.event_bytes + size(&event) > QUEUE_BYTES;

			if overflow && !last {
				item.events.clear();
				item.event_bytes = 0;
				item.finished = true;
				item.events.push_back(json!({"type": "error"}));
				item.events.push_back(closed(1009, ""));
				return false;
			}

			item.event_bytes += size(&event);
			item.events.push_back(event);
			return true;
		}
	};

	deliver(Ok(ServiceReply::Json(event.to_string())));
	keep
}

/// 閉じた出来事。
fn closed(code: u16, reason: &str) -> Value {
	json!({"type": "close", "code": code, "reason": reason})
}

/// 失敗を知らせて終える。理由は OS のエラー文を含めない。
fn fail(key: Key, generation: u64) {
	if push(key, generation, json!({"type": "error"}), false) {
		push(key, generation, closed(1006, ""), true);
	}
}

/// 証明書を確かめる設定。OS の一覧と同梱の一覧の両方を信頼する。
fn tls() -> Result<Connector, DeviceError> {
	static CONFIG: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();

	CONFIG
		.get_or_init(|| {
			let mut roots = rustls::RootCertStore::empty();

			roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
			roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);

			// aws-lc は一部のホストの組み立てに追加の道具が要るので、ring を使う。
			#[allow(deprecated)]
			let provider = Arc::new(rustls::crypto::ring::default_provider());
			let config = rustls::ClientConfig::builder_with_provider(provider)
				.with_safe_default_protocol_versions()
				.ok()?
				.with_root_certificates(roots)
				.with_no_client_auth();

			Some(Arc::new(config))
		})
		.clone()
		.map(Connector::Rustls)
		.ok_or(DeviceError::Io)
}

/// 宛先の名前と番号を取り出す。
fn address(url: &str) -> Option<(String, u16)> {
	let (scheme, rest) = url.split_once("://")?;
	let authority = rest.split(['/', '?']).next()?;
	let default = if scheme == "wss" { 443 } else { 80 };
	let (host, port) = match authority.rsplit_once(':') {
		Some((host, port)) if !port.contains(']') => (host, port.parse().ok()?),
		_ => (authority, default),
	};
	let host = host.trim_start_matches('[').trim_end_matches(']');

	(!host.is_empty()).then(|| (host.to_owned(), port))
}

/// 接続して開始の応答を確かめる。転送には従わない。
fn connect(url: &str) -> Option<WebSocket<MaybeTlsStream<TcpStream>>> {
	let (host, port) = address(url)?;
	let stream = (host.as_str(), port)
		.to_socket_addrs()
		.ok()?
		.find_map(|address| TcpStream::connect_timeout(&address, CONNECT).ok())?;

	stream.set_read_timeout(Some(CONNECT)).ok()?;
	stream.set_write_timeout(Some(CONNECT)).ok()?;

	let config = WebSocketConfig::default()
		.max_message_size(Some(SOCKET_MESSAGE_BYTES))
		.max_frame_size(Some(SOCKET_MESSAGE_BYTES));
	let connector = tls().ok()?;
	let (socket, _) =
		tungstenite::client_tls_with_config(url, stream, Some(config), Some(connector)).ok()?;

	// 読み取りの区切りは、開始の後で短くする。Windows では待ち時間が複製したソケットに
	// 共有されないため、実際に読むソケットに設定する。
	let stream = match socket.get_ref() {
		MaybeTlsStream::Plain(stream) => stream,
		MaybeTlsStream::Rustls(stream) => &stream.sock,
		_ => return None,
	};

	stream.set_read_timeout(Some(TICK)).ok()?;
	Some(socket)
}

/// 次の区切りで読み直せる失敗か。
fn again(error: &Error) -> bool {
	matches!(error, Error::Io(io) if matches!(
		io.kind(),
		ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
	))
}

/// 一つの接続の送受信。一覧から外れたら終える。
fn run(key: Key, generation: u64, url: &str) {
	let Some(mut socket) = connect(url) else {
		return fail(key, generation);
	};

	if !push(key, generation, json!({"type": "open"}), false) {
		return;
	}

	let mut closing: Option<Instant> = None;

	loop {
		let commands = {
			let mut sockets = sockets();
			let Some(item) = sockets
				.open
				.get_mut(&key)
				.filter(|item| item.generation == generation)
			else {
				// 置き換えられた接続は、合図だけ送って捨てる。
				drop(sockets);
				let _ = socket.close(None);
				let _ = socket.flush();
				return;
			};

			if item.waiter.is_none() && item.idle_since.elapsed() > ABANDONED {
				sockets.open.remove(&key);
				drop(sockets);
				let _ = socket.close(None);
				let _ = socket.flush();
				return;
			}

			item.command_bytes = 0;
			std::mem::take(&mut item.commands)
		};

		for command in commands {
			let result = match command {
				Command::Text(text) if closing.is_none() => socket.write(Message::text(text)),
				Command::Close(code) if closing.is_none() => {
					closing = Some(Instant::now());
					socket.close(Some(CloseFrame {
						code: CloseCode::from(code),
						reason: "".into(),
					}))
				}
				Command::Text(_) | Command::Close(_) => Ok(()),
			};

			if result.is_err_and(|error| !again(&error)) {
				return fail(key, generation);
			}
		}

		if socket.flush().is_err_and(|error| !again(&error)) && closing.is_none() {
			// 相手が閉じた後の書き込みは、次の読み取りで結果が分かる。
			if !socket.can_read() {
				return fail(key, generation);
			}
		}

		if closing.is_some_and(|since| since.elapsed() > CLOSING) {
			push(key, generation, closed(1006, ""), true);
			return;
		}

		match socket.read() {
			Ok(Message::Text(text)) => {
				let event = json!({"type": "message", "data": text.as_str()});

				if closing.is_none() && !push(key, generation, event, false) {
					return;
				}
			}
			// 文字列だけを扱う。
			Ok(Message::Binary(_)) => {
				let _ = socket.close(Some(CloseFrame {
					code: CloseCode::Unsupported,
					reason: "".into(),
				}));
				let _ = socket.flush();
				return fail(key, generation);
			}
			Ok(Message::Close(frame)) => {
				let (code, reason) = frame.map_or((1005, String::new()), |frame| {
					(u16::from(frame.code), frame.reason.as_str().to_owned())
				});
				let _ = socket.flush();

				push(key, generation, closed(code, &reason), true);
				return;
			}
			Ok(_) => {}
			Err(error) if again(&error) => {}
			Err(_) => return fail(key, generation),
		}
	}
}

#[cfg(test)]
mod tests;
