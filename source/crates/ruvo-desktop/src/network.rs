//! 通信を、一件ごとに別のスレッドで行う。
//!
//! 主な機能
//! - Cookie と認証情報を付けず、通常の通信は転送をたどらない
//! - 画像の取得は転送をたどる。https から http へは進まない
//! - 上限を超えた応答の打ち切り
//!
//! 証明書の検証は OS に任せる。内容は記録しない。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ruvo_platform::{DeviceError, HttpRequest, HttpResponse, SERVICE_IN_FLIGHT, ServiceReply};
use ureq::tls::{RootCerts, TlsConfig};

use crate::native::{Outcome, deliver};

/// OS 側の時間切れ（秒）。SDK が指定できる最長の 120 秒より長くし、先に SDK が中止する。
const LIMIT: u64 = 130;

/// 中止しても同期通信が終わるまではスレッドを追加できないようにする。
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct WorkerSlot;

impl WorkerSlot {
	/// 画像は Engine が別に同時取得数を管理する。通常の HTTP だけをここで数える。
	fn acquire(image: bool) -> Result<Option<Self>, DeviceError> {
		if image {
			return Ok(None);
		}

		ACTIVE
			.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
				(n < SERVICE_IN_FLIGHT).then_some(n + 1)
			})
			.map(|_| Some(Self))
			.map_err(|_| DeviceError::Busy)
	}
}

impl Drop for WorkerSlot {
	/// 通信の完了時もスレッドの起動失敗時も一度だけ枠を戻す。
	fn drop(&mut self) {
		ACTIVE.fetch_sub(1, Ordering::Relaxed);
	}
}

/// 通信を始める。中止した依頼の結果は Engine が捨てる。
pub(crate) fn start(token: u64, request: HttpRequest) -> Result<(), DeviceError> {
	let slot = WorkerSlot::acquire(request.binary)?;

	std::thread::Builder::new()
		.name("ruvo-network".to_owned())
		.spawn(move || {
			let reply = run(request);

			drop(slot);
			deliver(Outcome::Reply(token, reply));
		})
		.map(|_| ())
		.map_err(|_| DeviceError::Io)
}

/// OS の失敗を、固定の種類に直す。
fn failure(error: ureq::Error) -> DeviceError {
	match error {
		ureq::Error::Timeout(_) => DeviceError::Timeout,
		ureq::Error::BodyExceedsLimit(_) => DeviceError::TooLarge,
		_ => DeviceError::Io,
	}
}

/// 送る本文を決める。
///
/// 本文を持てるメソッドで本文を省くと、ureq は長さのない chunked で送り、411 で断るサーバーが
/// ある。fetch と同じく `content-length: 0` になるように、空の本文を渡す。
fn sent_body(method: &str, body: Option<Vec<u8>>) -> Option<Vec<u8>> {
	match method {
		"POST" | "PUT" | "PATCH" => Some(body.unwrap_or_default()),
		_ => body,
	}
}

/// 一件を最後まで読む。
fn run(request: HttpRequest) -> Result<ServiceReply, DeviceError> {
	let tls = TlsConfig::builder()
		.root_certs(RootCerts::PlatformVerifier)
		.build();
	let agent: ureq::Agent = ureq::Agent::config_builder()
		.http_status_as_error(false)
		.https_only(request.url.starts_with("https://"))
		.max_redirects(if request.binary { 5 } else { 0 })
		.max_redirects_will_error(false)
		.timeout_global(Some(Duration::from_secs(LIMIT)))
		.tls_config(tls)
		.build()
		.into();
	let mut builder = ureq::http::Request::builder()
		.method(request.method.as_str())
		.uri(request.url.as_str());

	for (name, value) in &request.headers {
		builder = builder.header(name, value);
	}

	let limit = request.response_limit();
	let mut response = match sent_body(&request.method, request.body) {
		Some(body) => agent.run(builder.body(body).map_err(|_| DeviceError::Invalid)?),
		None => agent.run(builder.body(()).map_err(|_| DeviceError::Invalid)?),
	}
	.map_err(failure)?;
	let status = response.status().as_u16();
	let headers: Vec<(String, String)> = response
		.headers()
		.iter()
		.filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
		.collect();
	let body = response
		.body_mut()
		.with_config()
		.limit(limit as u64)
		.read_to_vec()
		.map_err(failure)?;

	if request.binary {
		return ServiceReply::image(status, body);
	}

	HttpResponse::new(status, headers, body).map(ServiceReply::Http)
}

#[cfg(test)]
mod tests {
	use std::io::{Read, Write};
	use std::net::TcpListener;

	use super::*;

	/// 通信が終わるまで枠が埋まり、画像用の別枠は利用できる。
	#[test]
	fn holds_http_slots_until_the_worker_finishes() {
		let mut slots: Vec<_> = (0..SERVICE_IN_FLIGHT)
			.map(|_| WorkerSlot::acquire(false).unwrap().unwrap())
			.collect();

		assert!(matches!(WorkerSlot::acquire(false), Err(DeviceError::Busy)));
		assert!(WorkerSlot::acquire(true).unwrap().is_none());
		let slot = slots.pop().unwrap();

		std::thread::spawn(move || drop(slot)).join().unwrap();
		assert!(WorkerSlot::acquire(false).unwrap().is_some());
	}

	/// 1回の通信を受け、届いたヘッダーを小文字で返す。
	fn received(method: &str) -> String {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let url = format!("http://{}/", listener.local_addr().unwrap());
		let server = std::thread::spawn(move || {
			let (mut stream, _) = listener.accept().unwrap();
			let mut head = Vec::new();
			let mut byte = [0];

			while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 {
				head.push(byte[0]);
			}

			stream
				.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
				.unwrap();
			String::from_utf8(head).unwrap().to_lowercase()
		});
		let request = ureq::http::Request::builder().method(method).uri(url);
		let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();

		match sent_body(method, None) {
			Some(body) => agent.run(request.body(body).unwrap()).unwrap(),
			None => agent.run(request.body(()).unwrap()).unwrap(),
		};
		server.join().unwrap()
	}

	/// 本文のない POST は長さ0として送り、GET には本文の長さを付けない。
	#[test]
	fn missing_bodies_have_a_length() {
		for method in ["POST", "PUT", "PATCH"] {
			let head = received(method);

			assert!(head.contains("content-length: 0"), "{head}");
			assert!(!head.contains("transfer-encoding"), "{head}");
		}

		assert!(!received("GET").contains("content-length"));
	}
}
