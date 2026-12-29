// Node.js の http のうち、依頼を送る側を fetch の上に用意する。
"use strict";
require("ruvo-web:fetch");
const { Buffer } = require("ruvo-node:buffer");
const { Readable, Writable } = require("ruvo-node:stream");

class IncomingMessage extends Readable {
	constructor() {
		super({ read() {} });
		this.headers = {};
		this.rawHeaders = [];
		this.httpVersion = "1.1";
		this.complete = false;
	}
}

class ClientRequest extends Writable {
	#headers = new Map();
	#parts = [];
	#controller = new AbortController();
	#url;

	/** 依頼は `end` を呼んだときに送る。 */
	constructor(input, options, callback) {
		super();
		const settings = typeof input === "string" || input instanceof URL ? { ...options } : { ...input };
		const url = typeof input === "string" || input instanceof URL ? new URL(input) : null;
		const host = settings.hostname ?? settings.host ?? url?.hostname ?? "localhost";
		const port = settings.port ?? url?.port;

		this.path = settings.path ?? (url ? url.pathname + url.search : "/");
		this.method = (settings.method ?? "GET").toUpperCase();
		this.host = host;
		this.protocol = settings.protocol ?? url?.protocol ?? "http:";
		this.#url = `${this.protocol}//${host}${port ? `:${port}` : ""}${this.path}`;

		for (const [name, value] of Object.entries(settings.headers ?? {})) {
			this.setHeader(name, value);
		}

		if (settings.auth) {
			this.setHeader("authorization", `Basic ${Buffer.from(settings.auth).toString("base64")}`);
		}

		if (settings.timeout) {
			this.setTimeout(settings.timeout);
		}

		settings.signal?.addEventListener("abort", () => this.destroy(settings.signal.reason), { once: true });

		if (callback) {
			this.once("response", callback);
		}
	}

	setHeader(name, value) {
		this.#headers.set(String(name).toLowerCase(), value);
		return this;
	}

	getHeader(name) {
		return this.#headers.get(String(name).toLowerCase());
	}

	getHeaders() {
		return Object.fromEntries(this.#headers);
	}

	hasHeader(name) {
		return this.#headers.has(String(name).toLowerCase());
	}

	removeHeader(name) {
		this.#headers.delete(String(name).toLowerCase());
	}

	flushHeaders() {}

	setNoDelay() {}

	setSocketKeepAlive() {}

	/** 時間が過ぎたら知らせるだけで、止めるかは呼び出し側が決める。 */
	setTimeout(delay, callback) {
		if (callback) {
			this.once("timeout", callback);
		}

		const timer = setTimeout(() => this.emit("timeout"), delay);

		this.once("response", () => clearTimeout(timer));
		this.once("close", () => clearTimeout(timer));
		return this;
	}

	abort() {
		this.aborted = true;
		this.destroy(new Error("socket hang up"));
	}

	_write(chunk, encoding, callback) {
		this.#parts.push(Buffer.from(chunk, encoding === "buffer" ? undefined : encoding));
		callback();
	}

	_final(callback) {
		this.#send().catch((error) => this.destroy(error));
		callback();
	}

	_destroy(error, callback) {
		this.#controller.abort();
		callback(error);
	}

	/** 応答を最後まで受け取ってから、読む側に渡す。 */
	async #send() {
		const hasBody = this.#parts.length > 0 && this.method !== "GET" && this.method !== "HEAD";
		const headers = [...this.#headers].map(([name, value]) => [name, [value].flat().join(", ")]);
		const answer = await fetch(this.#url, {
			method: this.method, headers, redirect: "manual", signal: this.#controller.signal,
			...(hasBody ? { body: Buffer.concat(this.#parts) } : {}),
		});
		const message = new IncomingMessage();

		message.statusCode = answer.status;
		message.statusMessage = module.exports.STATUS_CODES[answer.status] ?? "";
		message.url = answer.url;
		message.req = this;
		answer.headers.forEach((value, name) => {
			message.headers[name] = value;
			message.rawHeaders.push(name, value);
		});

		const bytes = await answer.bytes();

		message.once("end", () => this.destroy());
		this.emit("response", message);
		message.push(Buffer.from(bytes));
		message.complete = true;
		message.push(null);
	}

	/** 書き終えても、応答が届くまでは片付けない。 */
	autoDestroy = false;
}

/** `request(url, options, callback)` と `request(options, callback)` の両方を受け付ける。 */
function request(input, options, callback) {
	return typeof options === "function"
		? new ClientRequest(input, undefined, options)
		: new ClientRequest(input, options, callback);
}

class Agent {
	constructor(options = {}) {
		this.options = options;
	}

	/** 接続の再利用は OS が決める。 */
	destroy() {}
}

module.exports = {
	Agent,
	ClientRequest,
	IncomingMessage,
	METHODS: ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"],
	STATUS_CODES: {
		200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content",
		301: "Moved Permanently", 302: "Found", 303: "See Other", 304: "Not Modified",
		307: "Temporary Redirect", 308: "Permanent Redirect", 400: "Bad Request", 401: "Unauthorized",
		403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 409: "Conflict", 410: "Gone",
		413: "Payload Too Large", 415: "Unsupported Media Type", 422: "Unprocessable Entity",
		429: "Too Many Requests", 500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway",
		503: "Service Unavailable", 504: "Gateway Timeout",
	},
	globalAgent: new Agent(),
	request,
	get(...args) {
		return request(...args).end();
	},
	createServer() {
		throw new Error("http.createServer is not supported in Ruvo");
	},
};
