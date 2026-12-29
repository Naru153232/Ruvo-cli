//! Engine が接続してくる WebSocket サーバー。

use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use anyhow::{Context, Result};
use ruvo_protocol::{EngineMessage, PROTOCOL_VERSION};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

const MAX_CLIENTS: usize = 32;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// トークンを確かめる前に受け取る大きさの上限。正しい `hello` は数百バイトに収まる。
const MAX_HELLO: usize = 4 * 1024;
/// 端末の名前の上限。
const MAX_PLATFORM: usize = 32;
/// 受け取らなくなった Engine（一時停止中のアプリなど）は切る。再接続すれば全件が届く。
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// 開発サーバー。
pub struct Server {
	address: SocketAddr,
	pub token: String,
	joined: Receiver<Client>,
	clients: Vec<Client>,
	next_id: u32,
}

/// 認証済みの接続。
struct Client {
	id: u32,
	platform: String,
	/// 表示に使う名前。同じプラットフォームが並ぶときは、2つ目から番号を付ける。
	name: String,
	socket: WebSocket<TcpStream>,
}

impl Client {
	/// 受信は待たず、素材を含む送信の間だけ書き込みの期限まで待てるようにする。
	fn send(&mut self, json: &str) -> Result<()> {
		self.socket.get_ref().set_nonblocking(false)?;
		self.socket.send(Message::text(json))?;
		self.socket.get_ref().set_nonblocking(true)?;
		Ok(())
	}
}

/// dev ループに渡す出来事。
pub enum Event {
	/// 接続した。全件を送る必要がある。
	Joined(u32, String),
	Message(String, EngineMessage),
	Left(String),
}

impl Server {
	/// ローカルの空きポートで待ち受ける。
	pub fn start() -> Result<Self> {
		let listener =
			TcpListener::bind(("127.0.0.1", 0)).context("Cannot start the development server")?;
		let address = listener.local_addr()?;
		let mut bytes = [0u8; 32];

		getrandom::fill(&mut bytes)
			.map_err(|e| anyhow::anyhow!("Cannot generate random numbers: {e}"))?;
		let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();

		let (tx, joined) = mpsc::sync_channel(MAX_CLIENTS);
		let expected = token.clone();

		crate::listener::listen(listener, move |stream| {
			if let Some(client) = handshake(stream, &expected) {
				let _ = tx.try_send(client);
			}
		})?;
		Ok(Self {
			address,
			token,
			joined,
			clients: Vec::new(),
			next_id: 0,
		})
	}

	/// Engine が接続する URL。
	pub fn url(&self) -> String {
		format!("ws://{}", self.address)
	}

	/// 新しい接続と、届いているメッセージを集める。待たない。
	pub fn poll(&mut self) -> Vec<Event> {
		let mut events = Vec::new();

		self.clients.retain_mut(|client| {
			// 連続して届いても、ファイルの監視と他の端末を待たせない。
			for _ in 0..64 {
				match client.socket.read() {
					Ok(Message::Text(text)) => {
						if let Ok(message) = EngineMessage::from_json(&text) {
							events.push(Event::Message(client.name.clone(), message));
						}
					}
					Ok(_) => {}
					Err(tungstenite::Error::Io(e))
						if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
					{
						return true;
					}
					Err(_) => {
						events.push(Event::Left(client.name.clone()));
						return false;
					}
				}
			}

			true
		});

		// つなぎ直した端末が元の名前を使えるように、切れた接続を外してから加える。
		while let Ok(mut client) = self.joined.try_recv() {
			if self.clients.len() == MAX_CLIENTS {
				continue;
			}

			self.next_id += 1;
			client.id = self.next_id;
			client.name = self.unused_name(&client.platform);
			events.push(Event::Joined(client.id, client.name.clone()));
			self.clients.push(client);
		}

		events
	}

	/// 接続中の端末と重ならない名前を決める。例: `web`、`web 2`。
	fn unused_name(&self, platform: &str) -> String {
		let mut name = platform.to_owned();
		let mut number = 2;

		while self.clients.iter().any(|client| client.name == name) {
			name = format!("{platform} {number}");
			number += 1;
		}

		name
	}

	/// `only` を指定すればその接続だけ、なければ全部に送る。
	pub fn send(&mut self, only: Option<u32>, json: &str) {
		// 送れなかった接続は閉じる。次の poll で取り除かれる。
		for client in &mut self.clients {
			if only.is_none_or(|id| id == client.id) && client.send(json).is_err() {
				let _ = client.socket.get_ref().shutdown(std::net::Shutdown::Both);
			}
		}
	}

	/// 接続中の Engine があるか。
	pub fn has_clients(&self) -> bool {
		!self.clients.is_empty()
	}
}

/// 開発用のページ以外から始まった、ブラウザの接続を断る。ネイティブのホストは Origin を送らない。
///
/// ほかのサイトのページも 127.0.0.1 へ接続でき、断らなければ受付のスレッドを占有できる。
// 失敗の型は tungstenite が決める。
#[allow(clippy::result_large_err)]
fn check_origin(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
	let local = request.headers().get_all("origin").iter().all(|origin| {
		origin
			.to_str()
			.ok()
			.and_then(|origin| origin.strip_prefix("http://127.0.0.1:"))
			.is_some_and(|port| port.parse::<u16>().is_ok())
	});

	if local {
		return Ok(response);
	}

	let mut refused = ErrorResponse::new(None);

	*refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
	Err(refused)
}

/// 端末が名乗る名前は画面に出すため、短い英数字だけを認める。
fn valid_platform(name: &str) -> bool {
	!name.is_empty()
		&& name.len() <= MAX_PLATFORM
		&& name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// hello のトークンと版が合う接続だけを返す。
fn handshake(stream: TcpStream, token: &str) -> Option<Client> {
	stream.set_nodelay(true).ok()?;
	stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).ok()?;
	stream.set_write_timeout(Some(WRITE_TIMEOUT)).ok()?;
	let limits = WebSocketConfig::default()
		.max_message_size(Some(MAX_HELLO))
		.max_frame_size(Some(MAX_HELLO));
	let mut socket =
		tungstenite::accept_hdr_with_config(stream, check_origin, Some(limits)).ok()?;
	let Message::Text(text) = socket.read().ok()? else {
		return None;
	};

	match EngineMessage::from_json(&text) {
		Ok(EngineMessage::Hello {
			protocol,
			token: got,
			platform,
		}) if protocol == PROTOCOL_VERSION && got == token && valid_platform(&platform) => {
			// 確かめた後は、長い記録も受け取れる既定の上限に戻す。
			socket.set_config(|config| {
				let default = WebSocketConfig::default();

				config.max_message_size = default.max_message_size;
				config.max_frame_size = default.max_frame_size;
			});
			// 未着の端末を待つと、その台数に比例して保存の受け付けが遅れる。
			socket.get_ref().set_nonblocking(true).ok()?;
			Some(Client {
				id: 0,
				name: String::new(),
				platform,
				socket,
			})
		}
		other => {
			if let Ok(EngineMessage::Hello { protocol, .. }) = other {
				eprintln!("Connection refused (protocol {protocol} or the token differs)");
			}

			let _ = socket.close(None);
			let _ = socket.flush();

			None
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use tungstenite::client::IntoClientRequest;

	/// `origin` を付けて接続し、`hello` を送った後に参加できたかを返す。
	fn joins(origin: Option<&str>, hello: &str) -> bool {
		let mut server = Server::start().unwrap();
		let mut request = server.url().into_client_request().unwrap();

		if let Some(origin) = origin {
			request
				.headers_mut()
				.insert("origin", origin.parse().unwrap());
		}

		let Ok((mut socket, _)) = tungstenite::connect(request) else {
			return false;
		};
		let hello = hello.replace("TOKEN", &server.token);
		let _ = socket.send(Message::text(hello));

		// 参加できれば届き、断られれば切れるまで待つ。
		for _ in 0..200 {
			if server
				.poll()
				.iter()
				.any(|event| matches!(event, Event::Joined(..)))
			{
				return true;
			}

			std::thread::sleep(Duration::from_millis(5));
		}

		false
	}

	/// ほかのサイトのページ、長すぎる `hello`、画面を乱す名前を断る。
	#[test]
	fn refuses_foreign_pages_and_bad_hello() {
		let hello = EngineMessage::hello("TOKEN", "web").to_json();

		assert!(joins(None, &hello));
		assert!(joins(Some("http://127.0.0.1:3000"), &hello));

		for origin in [
			"https://example.com",
			"null",
			"http://127.0.0.1.example.com",
			"http://127.0.0.1:80@example.com",
		] {
			assert!(!joins(Some(origin), &hello), "{origin}");
		}

		assert!(!joins(None, &format!("{hello}{}", " ".repeat(MAX_HELLO))));
		let odd = EngineMessage::hello("TOKEN", "web\u{1b}[2J").to_json();

		assert!(!joins(None, &odd));
	}
}
