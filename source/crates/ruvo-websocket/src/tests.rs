//! 手元の平文のサーバーで、送受信、終了、枠の数を確かめる。

use std::net::TcpListener;
use std::sync::mpsc;

use super::*;

/// 依頼を始め、結果を待つ。失敗したら、呼び出した行を示す。
#[track_caller]
fn ask(token: u64, op: SocketOp) -> Reply {
	let (send, receive) = mpsc::channel();

	start(token, op, move |reply| send.send(reply).unwrap())?;
	receive.recv_timeout(Duration::from_secs(10)).unwrap()
}

/// 次の出来事を読む。
#[track_caller]
fn next(session: u64, socket: u32) -> Value {
	match ask(session << 32 | 1, SocketOp::Receive { socket }) {
		Ok(ServiceReply::Json(text)) => serde_json::from_str(&text).unwrap(),
		_ => panic!("出来事ではない結果"),
	}
}

/// 届いた文字列を返し、"bye" で閉じるサーバー。
fn server() -> String {
	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let url = format!("ws://{}/echo", listener.local_addr().unwrap());

	thread::spawn(move || {
		for stream in listener.incoming() {
			let stream = stream.unwrap();

			thread::spawn(move || {
				let mut socket = tungstenite::accept(stream).unwrap();

				while let Ok(message) = socket.read() {
					if message.to_text().is_ok_and(|text| text == "bye") {
						let _ = socket.close(Some(CloseFrame {
							code: CloseCode::Normal,
							reason: "done".into(),
						}));
					} else if message.is_text() {
						socket.send(message).unwrap();
					}
				}
			});
		}
	});

	url
}

/// 接続の一覧は共有なので、一つの試験で順に確かめる。
#[test]
fn exchanges_text_and_closes() {
	let url = server();
	let open = |session: u64, socket| {
		ask(
			session << 32,
			SocketOp::Open {
				socket,
				url: url.clone(),
			},
		)
	};
	let send = |socket, data: &str| {
		ask(
			1 << 32,
			SocketOp::Send {
				socket,
				data: data.to_owned(),
			},
		)
	};

	assert!(open(1, 1).is_ok());
	assert_eq!(next(1, 1)["type"], "open");
	assert!(send(1, "こんにちは").is_ok());
	assert_eq!(next(1, 1)["data"], "こんにちは");
	assert!(send(1, "bye").is_ok());

	let event = next(1, 1);

	assert_eq!(event["type"], "close");
	assert_eq!(event["code"], 1000);
	assert_eq!(event["reason"], "done");
	assert!(matches!(send(1, "late"), Err(DeviceError::Unavailable)));

	// 自分から閉じる。
	assert!(open(1, 2).is_ok());
	assert_eq!(next(1, 2)["type"], "open");
	assert!(
		ask(
			1 << 32,
			SocketOp::Close {
				socket: 2,
				code: 3000
			}
		)
		.is_ok()
	);
	assert_eq!(next(1, 2)["type"], "close");

	// 同じ画面では上限で断り、新しい画面には古い接続を譲る。
	for socket in 0..SOCKET_LIMIT as u32 {
		assert!(open(1, 10 + socket).is_ok());
	}

	assert!(matches!(open(1, 99), Err(DeviceError::Busy)));
	assert!(open(2, 1).is_ok());
	assert_eq!(next(2, 1)["type"], "open");

	// 取り消した受信には結果を返さない。
	let (sender, receiver) = mpsc::channel();

	start(2 << 32 | 7, SocketOp::Receive { socket: 1 }, move |reply| {
		let _ = sender.send(reply);
	})
	.unwrap();
	cancel(2 << 32 | 7);
	assert!(receiver.recv_timeout(Duration::from_millis(100)).is_err());

	// つながらない宛先は、失敗と終了を順に知らせる。
	assert!(
		ask(
			2 << 32,
			SocketOp::Open {
				socket: 3,
				url: "ws://127.0.0.1:1/".to_owned(),
			}
		)
		.is_ok()
	);
	assert_eq!(next(2, 3)["type"], "error");
	assert_eq!(next(2, 3)["code"], 1006);

	// 終了する画面の受信だけを破棄し、別の画面が同じ番号で開いた接続は残す。
	assert!(open(3, 1).is_ok());
	assert_eq!(next(3, 1)["type"], "open");
	let owner = Session::for_request(2 << 32 | 8);
	let (sender, receiver) = mpsc::channel();

	start(2 << 32 | 9, SocketOp::Receive { socket: 1 }, move |reply| {
		let _ = sender.send(reply);
	})
	.unwrap();
	assert!(matches!(
		receiver.try_recv(),
		Err(mpsc::TryRecvError::Empty)
	));
	drop(owner);
	assert!(matches!(
		receiver.try_recv(),
		Err(mpsc::TryRecvError::Disconnected)
	));
	let sockets = sockets();

	assert!(!sockets.open.keys().any(|(session, _)| *session == 2));
	assert!(sockets.open.contains_key(&(3, 1)));
}
