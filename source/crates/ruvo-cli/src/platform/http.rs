//! 開発用の静的ファイル配信。127.0.0.1 だけで待ち受ける。

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

/// 要求の行とヘッダーの上限。
const MAX_REQUEST: u64 = 8 * 1024;

/// `root` の配信を別スレッドで始める。
pub fn serve(root: PathBuf, port: u16, url: &str, token: &str, scope: &str) -> Result<SocketAddr> {
	let listener = TcpListener::bind(("127.0.0.1", port))
		.with_context(|| format!("Cannot open port {port}"))?;
	let address = listener.local_addr()?;
	let root = root.canonicalize()?;
	let settings =
		serde_json::to_vec(&serde_json::json!({"url":url, "token":token, "storageScope":scope}))?;

	crate::listener::listen(listener, move |stream| {
		respond(stream, &root, address.port(), &settings);
	})?;
	Ok(address)
}

/// 1つの要求に答えて閉じる。
fn respond(stream: TcpStream, root: &Path, port: u16, settings: &[u8]) -> Option<()> {
	stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
	stream
		.set_write_timeout(Some(Duration::from_secs(5)))
		.ok()?;
	let mut reader = BufReader::new(&stream).take(MAX_REQUEST);
	let mut request = String::new();

	reader.read_line(&mut request).ok()?;
	let mut host = None;
	let mut dev_request = false;
	let mut same_origin = true;
	let mut validators = Vec::new();

	loop {
		let mut line = String::new();

		if reader.read_line(&mut line).ok()? == 0 || !line.ends_with("\r\n") {
			return None;
		}

		if line == "\r\n" {
			break;
		}

		let (name, value) = line.split_once(':')?;
		let value = value.trim();

		match name.to_ascii_lowercase().as_str() {
			"host" if host.is_none() => host = Some(value.to_string()),
			"host" => return None,
			"if-none-match" => validators.push(value.to_owned()),
			"x-ruvo-dev" => dev_request = value == "1",
			"sec-fetch-site" => same_origin &= value == "same-origin",
			"origin" => same_origin &= value == format!("http://127.0.0.1:{port}"),
			_ => {}
		}
	}

	let mut parts = request.split_whitespace();
	let (method, target) = (parts.next()?, parts.next()?);
	let allowed = host? == format!("127.0.0.1:{port}") && matches!(method, "GET" | "HEAD");
	let response = if !allowed {
		None
	} else if target == "/__ruvo/dev.json" {
		// 独自ヘッダーが必要な取得は同一オリジンの開発ページだけに認め、CORS は許可しない。
		(dev_request && same_origin).then(|| ("application/json", settings.to_vec()))
	} else {
		resolve(root, target).and_then(|mut path| {
			// 拡張子のないパスはアプリの画面とみなして、入口のページを返す。
			if path.extension().is_none() && !path.exists() {
				path = root.join("index.html");
			}

			let canonical = path.canonicalize().ok()?;

			if !canonical.starts_with(root) || !canonical.is_file() {
				return None;
			}

			Some((content_type(&path), fs::read(canonical).ok()?))
		})
	};
	send(&stream, method, response, &validators)
}

/// 開発用の設定やソースは保存させず、Wasm だけは内容が同じときに限り再転送を省く。
fn send(
	mut out: &TcpStream,
	method: &str,
	response: Option<(&str, Vec<u8>)>,
	validators: &[String],
) -> Option<()> {
	let (mut status, kind, body) = match response {
		Some((kind, body)) => ("200 OK", kind, body),
		None => ("404 Not Found", "text/plain", b"not found".to_vec()),
	};
	let cache = if kind == "application/wasm" {
		let tag = format!("\"{:x}\"", Sha256::digest(&body));
		let mut known = validators
			.iter()
			.flat_map(|list| list.split(','))
			.map(str::trim);

		if known.any(|value| value == "*" || value.strip_prefix("W/").unwrap_or(value) == tag) {
			status = "304 Not Modified";
		}

		format!("private, no-cache\r\nETag: {tag}")
	} else {
		"no-store".to_owned()
	};

	write!(
		out,
		"HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
		 Cache-Control: {cache}\r\nX-Content-Type-Options: nosniff\r\n\
		 Cross-Origin-Resource-Policy: same-origin\r\nX-Frame-Options: DENY\r\n\
		 Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
		body.len()
	)
	.ok()?;

	if method != "HEAD" && status != "304 Not Modified" {
		out.write_all(&body).ok()?;
	}

	Some(())
}

/// 要求のパスを `root` の中のファイルにする。外に出るパスは None。
fn resolve(root: &Path, target: &str) -> Option<PathBuf> {
	let path = target.split(['?', '#']).next()?.strip_prefix('/')?;
	let path = Path::new(if path.is_empty() { "index.html" } else { path });

	path.components()
		.all(|c| matches!(c, Component::Normal(_)))
		.then(|| root.join(path))
}

/// 拡張子から決める。wasm はこの値でないとブラウザが読み込めない。
fn content_type(path: &Path) -> &'static str {
	match path.extension().and_then(|e| e.to_str()) {
		Some("html") => "text/html; charset=utf-8",
		Some("js" | "mjs") => "text/javascript; charset=utf-8",
		Some("css") => "text/css; charset=utf-8",
		Some("wasm") => "application/wasm",
		Some("json") => "application/json",
		_ => "application/octet-stream",
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 接続を閉じるまで応答を読み、ヘッダーと本体を分ける。
	fn request(root: &Path, method: &str, path: &str, headers: &str) -> (String, String) {
		let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
		let address = listener.local_addr().unwrap();
		let mut client = TcpStream::connect(address).unwrap();

		write!(
			client,
			"{method} {path} HTTP/1.1\r\nHost: {address}\r\n{headers}\r\n"
		)
		.unwrap();
		respond(
			listener.accept().unwrap().0,
			root,
			address.port(),
			b"settings",
		)
		.unwrap();

		let mut result = String::new();

		client.read_to_string(&mut result).unwrap();
		let (head, body) = result.split_once("\r\n\r\n").unwrap();

		(head.to_owned(), body.to_owned())
	}

	/// 連続した再読み込みのときだけ本体を省き、同じ長さでも更新されたら必ず返す。
	#[test]
	fn validates_the_engine_by_content_and_keeps_settings_uncached() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().canonicalize().unwrap();
		let root = path.as_path();
		let wasm = root.join("ruvo-shell-web.wasm");
		let url = "/ruvo-shell-web.wasm";

		fs::write(&wasm, b"one").unwrap();
		let (first, body) = request(root, "GET", url, "");
		let tag = first
			.lines()
			.find_map(|line| line.strip_prefix("ETag: "))
			.unwrap();
		let headers = format!("If-None-Match: \"old\", W/{tag}\r\n");

		assert!(first.contains("Cache-Control: private, no-cache"));
		assert_eq!(body, "one");
		for method in ["GET", "HEAD"] {
			let (head, body) = request(root, method, url, &headers);

			assert!(head.starts_with("HTTP/1.1 304"));
			assert!(head.contains(tag));
			assert!(body.is_empty());
		}

		fs::write(&wasm, b"two").unwrap();
		let (updated, body) = request(root, "GET", url, &headers);

		assert!(updated.starts_with("HTTP/1.1 200"));
		assert!(!updated.contains(tag));
		assert_eq!(body, "two");
		let headers = format!("{headers}X-Ruvo-Dev: 1\r\n");
		let (head, body) = request(root, "GET", "/__ruvo/dev.json", &headers);

		assert!(!head.contains("ETag"));
		assert!(head.contains("Cache-Control: no-store"));
		assert_eq!(body, "settings");
	}

	/// ディレクトリの外は読めない。
	#[test]
	fn rejects_paths_outside_root() {
		let root = Path::new("/r");

		assert_eq!(resolve(root, "/"), Some(root.join("index.html")));
		assert_eq!(resolve(root, "/a/b.js?v=1"), Some(root.join("a/b.js")));

		for bad in ["/../secret", "//etc/passwd", "a.js"] {
			assert_eq!(resolve(root, bad), None, "{bad}");
		}
	}
}
