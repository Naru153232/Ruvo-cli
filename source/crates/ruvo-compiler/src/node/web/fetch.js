// ホストの通信を使う fetch。http には設定で許したアプリだけがつなぎ、Cookie は送らない。
import { deviceError, host, submit } from "ruvo/operation";
import "ruvo-web:body";
import { install } from "ruvo-web:install";

/** 同時に送る数と、転送をたどる回数の上限。 */
const PARALLEL = 6;
const REDIRECTS = 20;
/** ブラウザと同じく、指定しても無視するヘッダー。 */
const FORBIDDEN = new Set([
	"accept-charset", "accept-encoding", "access-control-request-headers",
	"access-control-request-method", "connection", "content-length", "cookie", "cookie2", "date", "dnt",
	"expect", "host", "keep-alive", "origin", "permissions-policy", "referer", "set-cookie", "te",
	"trailer", "transfer-encoding", "upgrade", "via",
]);

let running = 0;
const waiting = [];

/** 枠が空くまで待つ。待つ間に中止されたら、列から外してすぐに失敗させる。 */
function turn(signal) {
	return new Promise((resolve, reject) => {
		const abort = () => {
			waiting.splice(waiting.indexOf(start), 1);
			reject(signal.reason);
		};
		const start = () => {
			signal.removeEventListener("abort", abort);
			resolve();
		};

		waiting.push(start);
		signal.addEventListener("abort", abort, { once: true });
	});
}

/** 送信中の数を抑え、空くまで待つ。 */
async function limited(work, signal) {
	if (running >= PARALLEL) {
		await turn(signal);
	} else {
		running++;
	}

	try {
		return await work();
	} finally {
		// 枠は、待っている依頼があればそのまま渡す。
		if (waiting.length) {
			waiting.shift()();
		} else {
			running--;
		}
	}
}

/** バイト列を Base64 にする。 */
function toBase64(bytes) {
	let text = "";

	for (let at = 0; at < bytes.length; at += 8192) {
		text += String.fromCharCode.apply(null, bytes.subarray(at, at + 8192));
	}

	return btoa(text);
}

/** Base64 をバイト列に戻す。 */
function fromBase64(data) {
	const text = atob(data);
	const bytes = new Uint8Array(text.length);

	for (let index = 0; index < text.length; index++) {
		bytes[index] = text.charCodeAt(index);
	}

	return bytes;
}

/** ホストに一回の通信を頼む。 */
function send(message, signal) {
	return new Promise((resolve, reject) => {
		let stop = null;
		const abort = () => {
			stop?.();
			reject(signal.reason);
		};
		const settle = (finish) => (value) => {
			signal.removeEventListener("abort", abort);
			finish(value);
		};
		const engine = host();

		if (engine?.hostInfo?.network !== true) {
			reject(new TypeError("fetch failed: this host has no network support"));
			return;
		}

		signal.addEventListener("abort", abort);

		try {
			stop = submit(engine, "service", ["network", JSON.stringify(message)], {
				finish: settle((value) => {
					try {
						resolve(JSON.parse(value));
					} catch {
						reject(new TypeError("fetch failed"));
					}
				}),
				fail: settle((error) => reject(new TypeError(`fetch failed: ${error.message}`, { cause: error }))),
			});
		} catch (error) {
			settle(reject)(new TypeError(`fetch failed: ${deviceError(error).message}`, { cause: error }));
		}
	});
}

/** `data:` の URL は通信せずに読む。 */
function readData(url) {
	const [, type, base64, data] = /^data:([^,]*?)(;\s*base64)?,(.*)$/is.exec(url) ?? [];

	if (data === undefined) {
		throw new TypeError("fetch failed: invalid data URL");
	}

	const text = data.replace(/#.*$/s, "");
	const bytes = base64 ? fromBase64(decodeURIComponent(text)) : Uint8Array.from(
		text.replace(/%([0-9a-f]{2})/gi, (_, code) => String.fromCharCode(parseInt(code, 16))),
		(character) => character.charCodeAt(0),
	);

	return new Response(bytes, { headers: { "content-type": type || "text/plain;charset=US-ASCII" } });
}

/** 転送をたどりながら、最後の応答を返す。 */
async function exchange(request) {
	let url = new URL(request.url);
	let { method } = request;
	const headers = Object.fromEntries([...request.headers].filter(([name]) =>
		!FORBIDDEN.has(name) && !/^(?:proxy|sec)-/.test(name)));
	const hasBody = method !== "GET" && method !== "HEAD";
	let body = hasBody ? toBase64(await request.bytes()) : null;

	for (let count = 0; count <= REDIRECTS; count++) {
		if (!/^https?:$/.test(url.protocol) || url.username || url.password) {
			throw new TypeError(`fetch failed: only https and http URLs without credentials are supported (${url.origin})`);
		}

		request.signal.throwIfAborted();
		const answer = await send(
			{ method, url: url.href.replace(/#.*$/, ""), headers, body, raw: true }, request.signal,
		);
		const target = answer.headers.location;
		const moved = [301, 302, 303, 307, 308].includes(answer.status) && target !== undefined;

		if (moved && request.redirect === "error") {
			throw new TypeError("fetch failed: the response was a redirect");
		}

		if (!moved || request.redirect === "manual") {
			const empty = [204, 205, 304].includes(answer.status) || method === "HEAD";
			const response = new Response(empty ? null : fromBase64(answer.body), {
				status: answer.status, headers: answer.headers,
			});

			return Object.assign(response, { type: "basic", url: url.href, redirected: count > 0 });
		}

		const next = new URL(target, url);

		if ((answer.status === 303 && method !== "HEAD" && method !== "GET")
			|| ((answer.status === 301 || answer.status === 302) && method === "POST")) {
			method = "GET";
			body = null;

			for (const name of ["content-type", "content-language", "content-encoding", "content-location"]) {
				delete headers[name];
			}
		}

		// 認証用の値を、別の宛先に渡さない。
		if (next.origin !== url.origin) {
			delete headers.authorization;
		}

		url = next;
	}

	throw new TypeError("fetch failed: too many redirects");
}

/** 標準の fetch と同じ形で、応答か失敗を返す。 */
async function fetch(input, init) {
	const request = new Request(input, init);

	request.signal.throwIfAborted();

	if (/^data:/i.test(request.url)) {
		return readData(request.url);
	}

	return limited(() => exchange(request), request.signal);
}

install({ fetch });
