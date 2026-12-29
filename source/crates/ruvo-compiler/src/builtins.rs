//! npm のパッケージが読む Node.js の組み込みモジュールの代わりを用意する。
//!
//! `buffer`、`stream`、`crypto` などはよく使う範囲を同梱する。ファイル、プロセスなどは
//! アプリから使えないので空のモジュールにする。アプリ自身のコードからは、中身のある
//! ものだけを import できる。ブラウザ標準の機能の代わりも、ここに置く。

use std::path::Path;
use std::sync::OnceLock;

use crate::sdk::Embedded;
use crate::{Diagnostics, Module, script};

/// 中身のないモジュールの id。`package.json` の `browser` が `false` の指定にも使う。
pub(crate) const EMPTY: &str = "ruvo-node:empty";

/// 入っていない部品を、あれば使うつもりで読んだときのモジュールの id。評価すると失敗する。
pub(crate) const MISSING: &str = "ruvo-node:missing";

/// `fs` の代わり。関数は持たず、入れ物だけがある。
const FILES: &str = "ruvo-node:fs";

/// id と埋め込んだソース。`ruvo-web:` は、ブラウザ標準の機能がないホストに同じ機能を足す。
const SOURCES: [(&str, &str); 41] = [
	(EMPTY, include_str!("node/empty.js")),
	// 使わなくても、読み込み時に `fs.promises` の中身を取り出すライブラリがある。
	(FILES, "exports.constants = {}; exports.promises = {};"),
	("ruvo-node:events", include_str!("node/events.js")),
	("ruvo-node:path", include_str!("node/path.js")),
	("ruvo-node:util", include_str!("node/util.js")),
	("ruvo-node:buffer", include_str!("node/buffer.js")),
	("ruvo-node:process", include_str!("node/process.js")),
	("ruvo-node:stream", include_str!("node/stream.js")),
	("ruvo-node:crypto", include_str!("node/crypto.js")),
	("ruvo-node:url", include_str!("node/url.js")),
	("ruvo-node:querystring", include_str!("node/querystring.js")),
	(
		"ruvo-node:string_decoder",
		include_str!("node/string_decoder.js"),
	),
	("ruvo-node:assert", include_str!("node/assert.js")),
	(
		"ruvo-node:assert/strict",
		"module.exports = require('ruvo-node:assert').strict;",
	),
	("ruvo-node:http", include_str!("node/http.js")),
	("ruvo-node:https", include_str!("node/https.js")),
	("ruvo-node:hashes", include_str!("node/hashes.js")),
	("ruvo-node:small", include_str!("node/small.js")),
	(MISSING, include_str!("node/missing.js")),
	("ruvo-web:install", include_str!("node/web/install.js")),
	("ruvo-web:text", include_str!("node/web/text.js")),
	("ruvo-web:events", include_str!("node/web/events.js")),
	("ruvo-web:crypto", include_str!("node/web/crypto.js")),
	("ruvo-web:url", include_str!("node/web/url.js")),
	("ruvo-web:streams", include_str!("node/web/streams.js")),
	("ruvo-web:body", include_str!("node/web/body.js")),
	("ruvo-web:fetch", include_str!("node/web/fetch.js")),
	("ruvo-web:xhr", include_str!("node/web/xhr.js")),
	("ruvo-web:socket", include_str!("node/web/socket.js")),
	("ruvo-web:clone", include_str!("node/web/clone.js")),
	(
		"ruvo-node:async_hooks",
		"module.exports = require('ruvo-node:small').async_hooks;",
	),
	(
		"ruvo-node:diagnostics_channel",
		"module.exports = require('ruvo-node:small').diagnostics_channel;",
	),
	(
		"ruvo-node:os",
		"module.exports = require('ruvo-node:small').os;",
	),
	(
		"ruvo-node:perf_hooks",
		"module.exports = require('ruvo-node:small').perf_hooks;",
	),
	(
		"ruvo-node:timers",
		"module.exports = require('ruvo-node:small').timers;",
	),
	(
		"ruvo-node:tty",
		"module.exports = require('ruvo-node:small').tty;",
	),
	(
		"ruvo-node:worker_threads",
		"module.exports = require('ruvo-node:small').worker_threads;",
	),
	(
		"ruvo-node:stream/promises",
		"module.exports = require('ruvo-node:stream').promises;",
	),
	(
		"ruvo-node:timers/promises",
		"module.exports = require('ruvo-node:small').timers.promises;",
	),
	(
		"ruvo-node:util/types",
		"module.exports = require('ruvo-node:util').types;",
	),
	(
		"ruvo-node:stream/web",
		"require('ruvo-web:streams'); const { ReadableStream, WritableStream, TransformStream } = globalThis; module.exports = { ReadableStream, WritableStream, TransformStream };",
	),
];

/// 代わりを空にする組み込みモジュール。
const ABSENT: [&str; 21] = [
	"child_process",
	"cluster",
	"constants",
	"dgram",
	"dns",
	"domain",
	"fs",
	"http2",
	"inspector",
	"module",
	"net",
	"punycode",
	"readline",
	"repl",
	"sys",
	"tls",
	"trace_events",
	"v8",
	"vm",
	"wasi",
	"zlib",
];

/// このモジュールが用意する id か。
pub(crate) fn is_builtin(id: &str) -> bool {
	SOURCES.iter().any(|(known, _)| *known == id)
}

/// Node.js の組み込みモジュールのうち、中身を用意したものの id を返す。
pub(crate) fn provided(specifier: &str) -> Option<&'static str> {
	let name = specifier.strip_prefix("node:").unwrap_or(specifier);
	let name = match name {
		"path/posix" | "path/win32" => "path",
		// 中で分けて使うための名前と、中身のない `fs`。
		"hashes" | "small" | "missing" | "empty" | "fs" => return None,
		other => other,
	};

	SOURCES
		.iter()
		.find(|(id, _)| id.strip_prefix("ruvo-node:") == Some(name))
		.map(|(id, _)| *id)
}

/// Node.js の組み込みモジュールの名前なら、代わりの id を返す。`fs/promises` の形も対象。
pub(crate) fn substitute(specifier: &str) -> Option<&'static str> {
	let name = specifier.strip_prefix("node:").unwrap_or(specifier);
	let base = name.split_once('/').map_or(name, |(base, _)| base);

	if name == "fs" {
		return Some(FILES);
	}

	provided(specifier).or_else(|| ABSENT.contains(&base).then_some(EMPTY))
}

/// 変換済みの代わりのモジュールを返す。
pub(crate) fn lookup(id: &str) -> Option<Result<&'static Embedded, &'static Diagnostics>> {
	static CACHE: [OnceLock<Result<Embedded, Diagnostics>>; SOURCES.len()] =
		[const { OnceLock::new() }; SOURCES.len()];
	let index = SOURCES.iter().position(|(known, _)| *known == id)?;
	let (id, source) = SOURCES[index];
	let result = CACHE[index].get_or_init(|| {
		let compiled = script::compile(Path::new(""), "builtin.js", source).map_err(Diagnostics)?;

		Ok(Embedded {
			module: Module {
				id: id.to_string(),
				code: compiled.code,
				map: None,
			},
			imports: compiled.imports,
		})
	});

	Some(result.as_ref())
}
