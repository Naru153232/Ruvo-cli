//! 開発サーバーで同時に受け付ける要求数を制限する。

use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

/// CLI の寿命中だけ、固定数のスレッドで接続を待つ。リクエストごとにスレッドを増やさない。
pub fn listen(
	listener: TcpListener,
	handle: impl Fn(TcpStream) + Send + Sync + 'static,
) -> io::Result<()> {
	let handle = Arc::new(handle);
	let listener = Arc::new(listener);

	for _ in 0..4 {
		let handle = handle.clone();
		let listener = listener.clone();

		thread::Builder::new()
			.name("ruvo-dev".to_string())
			.spawn(move || {
				for connection in listener.incoming() {
					match connection {
						Ok(stream) => handle(stream),
						Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
						Err(_) => break,
					}
				}
			})?;
	}

	Ok(())
}
