//! テスト用の Engine の代役。受け取った update を `RUVO_FAKE_LOG` に1行ずつ書く。

use std::fs::OpenOptions;
use std::io::Write;

use ruvo_protocol::{DEV_URL_ENV, EngineMessage, ServerMessage, TOKEN_ENV};

/// 接続して受信内容を記録する。
fn main() {
	let url = std::env::var(DEV_URL_ENV).unwrap();
	let token = std::env::var(TOKEN_ENV).unwrap();
	let log = std::env::var("RUVO_FAKE_LOG").unwrap();
	let mut log = OpenOptions::new()
		.create(true)
		.append(true)
		.open(log)
		.unwrap();

	// 再接続の確認のため、2回目の接続は1件受け取ったあとに始める。
	let mut extra = None;
	let (mut socket, _) = tungstenite::connect(&url).unwrap();

	socket
		.send(EngineMessage::hello(&token, "headless").to_json().into())
		.unwrap();

	while let Ok(message) = socket.read() {
		let Ok(text) = message.into_text() else { break };

		writeln!(log, "{text}").unwrap();
		let ServerMessage::Update(update) = ServerMessage::from_json(&text).unwrap() else {
			continue;
		};
		let applied = EngineMessage::Applied {
			rev: update.rev,
			ms: 0.0,
		};

		socket.send(applied.to_json().into()).unwrap();

		if extra.is_none() {
			let (mut second, _) = tungstenite::connect(&url).unwrap();

			second
				.send(EngineMessage::hello(&token, "second").to_json().into())
				.unwrap();
			let full = second.read().unwrap().into_text().unwrap();

			writeln!(log, "second {full}").unwrap();
			// 間違ったトークンは何も受け取れない。
			let (mut bad, _) = tungstenite::connect(&url).unwrap();

			bad.send(EngineMessage::hello("wrong", "bad").to_json().into())
				.unwrap();
			let rejected = !matches!(bad.read(), Ok(m) if m.is_text());

			writeln!(log, "rejected {rejected}").unwrap();
			extra = Some(second);
		}
	}
}
