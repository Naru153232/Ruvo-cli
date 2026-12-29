// 通信で受け渡す内容。Blob、File、FormData、Headers、Request、Response を用意する。
import "ruvo-web:events";
import "ruvo-web:text";
import "ruvo-web:url";
import { install } from "ruvo-web:install";
import { isDisturbed } from "ruvo-web:streams";

const encoder = new TextEncoder();

/** 複数のバイト列をつなぐ。 */
function concat(parts) {
	const bytes = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
	let at = 0;

	for (const part of parts) {
		bytes.set(part, at);
		at += part.length;
	}

	return bytes;
}

/** 文字列、バイト列、Blob の写しを作る。 */
function toBytes(part) {
	if (part instanceof Blob) {
		return contents.get(part);
	}

	if (ArrayBuffer.isView(part)) {
		return new Uint8Array(part.buffer, part.byteOffset, part.byteLength).slice();
	}

	return part instanceof ArrayBuffer ? new Uint8Array(part).slice() : encoder.encode(String(part));
}

/** Blob の中身。 */
const contents = new WeakMap();

class Blob {
	constructor(parts = [], { type = "" } = {}) {
		contents.set(this, concat(Array.from(parts, toBytes)));
		this.type = /[^\x20-\x7e]/.test(type) ? "" : String(type).toLowerCase();
	}

	get size() {
		return contents.get(this).length;
	}

	slice(start = 0, end = this.size, type = "") {
		return new Blob([contents.get(this).slice(start, end)], { type });
	}

	async arrayBuffer() {
		return contents.get(this).slice().buffer;
	}

	async bytes() {
		return contents.get(this).slice();
	}

	async text() {
		return new TextDecoder().decode(contents.get(this));
	}

	stream() {
		return streamOf(contents.get(this).slice());
	}

	get [Symbol.toStringTag]() {
		return "Blob";
	}
}

class File extends Blob {
	constructor(parts, name, options = {}) {
		super(parts, options);
		this.name = String(name);
		this.lastModified = options.lastModified ?? Date.now();
	}

	get [Symbol.toStringTag]() {
		return "File";
	}
}

/** 一度で送り終えるストリームにする。 */
function streamOf(bytes) {
	return new ReadableStream({
		start(controller) {
			if (bytes.length) {
				controller.enqueue(bytes);
			}

			controller.close();
		},
	});
}

class FormData {
	#items = [];

	/** Blob は名前を持つ File にそろえる。 */
	#item(name, value, filename) {
		const content = !(value instanceof Blob) ? String(value)
			: value instanceof File && filename === undefined ? value
			: new File([value], filename ?? value.name ?? "blob", { type: value.type });

		return [String(name), content];
	}

	append(name, value, filename) {
		this.#items.push(this.#item(name, value, filename));
	}

	set(name, value, filename) {
		const at = this.#items.findIndex((item) => item[0] === String(name));
		const item = this.#item(name, value, filename);

		if (at < 0) {
			this.#items.push(item);
		} else {
			this.#items = this.#items.filter((other, index) => index <= at || other[0] !== item[0]);
			this.#items[at] = item;
		}
	}

	delete(name) {
		this.#items = this.#items.filter((item) => item[0] !== String(name));
	}

	get(name) {
		return this.#items.find((item) => item[0] === String(name))?.[1] ?? null;
	}

	getAll(name) {
		return this.#items.filter((item) => item[0] === String(name)).map((item) => item[1]);
	}

	has(name) {
		return this.#items.some((item) => item[0] === String(name));
	}

	forEach(callback, self) {
		for (const [name, value] of this) {
			callback.call(self, value, name, this);
		}
	}

	*entries() {
		yield* this.#items.map((item) => [...item]);
	}

	*keys() {
		yield* this.#items.map((item) => item[0]);
	}

	*values() {
		yield* this.#items.map((item) => item[1]);
	}

	[Symbol.iterator]() {
		return this.entries();
	}

	get [Symbol.toStringTag]() {
		return "FormData";
	}
}

/** `multipart/form-data` の本文と、その種類を作る。 */
function encodeForm(form) {
	const boundary = `----RuvoFormBoundary${Math.random().toString(36).slice(2)}${Date.now().toString(36)}`;
	const quote = (text) => text.replace(/\r\n|\r|\n/g, "%0D%0A").replace(/"/g, "%22");
	const parts = [];

	for (const [name, value] of form) {
		const isFile = value instanceof File;

		parts.push(
			encoder.encode(`--${boundary}\r\nContent-Disposition: form-data; name="${quote(name)}"`
				+ (isFile
					? `; filename="${quote(value.name)}"\r\nContent-Type: ${value.type || "application/octet-stream"}`
					: "")
				+ "\r\n\r\n"),
			isFile ? contents.get(value) : encoder.encode(value.replace(/\r\n|\r|\n/g, "\r\n")),
			encoder.encode("\r\n"),
		);
	}

	parts.push(encoder.encode(`--${boundary}--\r\n`));
	return [concat(parts), `multipart/form-data; boundary=${boundary}`];
}

/** `multipart/form-data` の本文を読む。 */
function decodeForm(bytes, boundary) {
	const form = new FormData();
	// 一バイトを一文字にして区切りを探し、中身は元のバイト列から切り出す。
	const text = Array.from(bytes, (byte) => String.fromCharCode(byte)).join("");
	let at = text.indexOf(`--${boundary}`);

	while (at >= 0) {
		const start = at + boundary.length + 2;
		const head = text.indexOf("\r\n\r\n", start);
		const end = text.indexOf(`\r\n--${boundary}`, head);

		if (text.startsWith("--", start) || head < 0 || end < 0) {
			break;
		}

		const lines = new TextDecoder().decode(bytes.subarray(start, head));
		const name = /[;\s]name="([^"]*)"/i.exec(lines)?.[1] ?? "";
		const filename = /filename="([^"]*)"/i.exec(lines)?.[1];
		const content = bytes.slice(head + 4, end);

		form.append(name, filename === undefined
			? new TextDecoder().decode(content)
			: new File([content], filename, { type: /content-type:\s*(\S+)/i.exec(lines)?.[1] ?? "" }));
		at = end + 2;
	}

	return form;
}

class Headers {
	#items = new Map();

	/** ほかの Headers、組の並び、オブジェクトを受け取る。 */
	constructor(init) {
		if (init && typeof init === "object") {
			const items = typeof init[Symbol.iterator] === "function" ? init : Object.entries(init);

			for (const [name, value] of items) {
				this.append(name, value);
			}
		}
	}

	/** 名前は小文字にそろえ、使えない文字を断る。 */
	#name(name) {
		const text = String(name).toLowerCase();

		if (!/^[a-z0-9!#$%&'*+.^_`|~-]+$/.test(text)) {
			throw new TypeError(`Invalid header name: ${text}`);
		}

		return text;
	}

	/** 値の前後の空白を除き、行の区切りを断る。 */
	#value(value) {
		const text = String(value).trim();

		if (/[\0\r\n]/.test(text)) {
			throw new TypeError("Invalid header value");
		}

		return text;
	}

	append(name, value) {
		const key = this.#name(name);
		const text = this.#value(value);

		this.#items.set(key, this.#items.has(key) ? `${this.#items.get(key)}, ${text}` : text);
	}

	set(name, value) {
		this.#items.set(this.#name(name), this.#value(value));
	}

	get(name) {
		return this.#items.get(this.#name(name)) ?? null;
	}

	/** Cookie は OS の側で取り除くので、いつも空になる。 */
	getSetCookie() {
		return [];
	}

	has(name) {
		return this.#items.has(this.#name(name));
	}

	delete(name) {
		this.#items.delete(this.#name(name));
	}

	forEach(callback, self) {
		for (const [name, value] of this) {
			callback.call(self, value, name, this);
		}
	}

	*entries() {
		yield* [...this.#items].sort(([a], [b]) => (a < b ? -1 : 1));
	}

	*keys() {
		for (const [name] of this) {
			yield name;
		}
	}

	*values() {
		for (const [, value] of this) {
			yield value;
		}
	}

	[Symbol.iterator]() {
		return this.entries();
	}

	get [Symbol.toStringTag]() {
		return "Headers";
	}
}

/** 本文を、バイト列かストリームと、既定の種類にする。 */
function extract(source) {
	if (source === null || source === undefined) {
		return { bytes: null, stream: null, type: null };
	}

	if (source instanceof ReadableStream) {
		return { bytes: null, stream: source, type: null };
	}

	if (source instanceof FormData) {
		const [bytes, type] = encodeForm(source);

		return { bytes, stream: null, type };
	}

	const type = source instanceof Blob ? source.type || null
		: source instanceof URLSearchParams ? "application/x-www-form-urlencoded;charset=UTF-8"
		: ArrayBuffer.isView(source) || source instanceof ArrayBuffer ? null : "text/plain;charset=UTF-8";

	return { bytes: toBytes(source), stream: null, type };
}

/** Request と Response に共通する、本文の読み取り。 */
class Body {
	#content;
	#stream = null;
	#used = false;

	/** 種類の指定がなければ、本文から決めた種類をヘッダーに足す。 */
	_open(source, headers) {
		this.#content = extract(source);

		if (this.#content.type && !headers.has("content-type")) {
			headers.set("content-type", this.#content.type);
		}
	}

	/** 複製のために、ストリームを二つに分ける。 */
	_copy() {
		if (this.bodyUsed || this.#stream?.locked) {
			throw new TypeError("The body has already been used");
		}

		if (!this.#content.stream && !this.#stream) {
			return this.#content.bytes;
		}

		const [own, other] = this.body.tee();

		this.#content = { bytes: null, stream: own };
		this.#stream = null;
		return other;
	}

	get body() {
		if (!this.#stream && this.#content.bytes) {
			this.#stream = streamOf(this.#used ? new Uint8Array(0) : this.#content.bytes);

			// 既に text() などで読んだ内容は、もう一度読ませない。
			if (this.#used) {
				this.#stream.getReader();
			}
		}

		return this.#stream ?? this.#content.stream;
	}

	get bodyUsed() {
		const stream = this.#stream ?? this.#content.stream;

		return this.#used || (stream !== null && isDisturbed(stream));
	}

	/** 一度だけ、最後まで読む。 */
	async bytes() {
		const stream = this.#stream ?? this.#content.stream;

		if (this.bodyUsed || stream?.locked) {
			throw new TypeError("The body has already been used");
		}

		if (!stream) {
			this.#used = this.#content.bytes !== null;
			return this.#content.bytes ?? new Uint8Array(0);
		}

		const parts = [];

		this.#used = true;

		for await (const part of stream) {
			parts.push(toBytes(part));
		}

		return concat(parts);
	}

	async arrayBuffer() {
		return (await this.bytes()).slice().buffer;
	}

	async text() {
		return new TextDecoder().decode(await this.bytes());
	}

	async json() {
		return JSON.parse(await this.text());
	}

	async blob() {
		return new Blob([await this.bytes()], { type: this.headers.get("content-type") ?? "" });
	}

	async formData() {
		const type = this.headers.get("content-type") ?? "";
		const boundary = /boundary="?([^";]+)"?/i.exec(type)?.[1];

		if (/^multipart\/form-data/i.test(type) && boundary) {
			return decodeForm(await this.bytes(), boundary);
		}

		if (!/^application\/x-www-form-urlencoded/i.test(type)) {
			throw new TypeError("The body is not form data");
		}

		const form = new FormData();

		for (const [name, value] of new URLSearchParams(await this.text())) {
			form.append(name, value);
		}

		return form;
	}
}

class Request extends Body {
	constructor(input, init = {}) {
		super();
		const base = input instanceof Request ? input : null;

		this.url = base ? base.url : new URL(String(input)).href;
		const method = String(init.method ?? base?.method ?? "GET");

		this.method = /^(?:get|head|post|put|delete|options)$/i.test(method) ? method.toUpperCase() : method;
		this.headers = new Headers(init.headers ?? base?.headers);
		this.signal = init.signal ?? base?.signal ?? new AbortController().signal;

		for (const [name, value] of Object.entries({
			mode: "cors", credentials: "same-origin", cache: "default", redirect: "follow",
			referrer: "about:client", referrerPolicy: "", integrity: "", keepalive: false,
		})) {
			this[name] = init[name] ?? base?.[name] ?? value;
		}

		const body = init.body ?? (base ? base._copy() : null);

		if (body !== null && (this.method === "GET" || this.method === "HEAD")) {
			throw new TypeError("A request with a GET or HEAD method cannot have a body");
		}

		this._open(body, this.headers);
	}

	clone() {
		return new Request(this);
	}

	get [Symbol.toStringTag]() {
		return "Request";
	}
}

class Response extends Body {
	constructor(body = null, { status = 200, statusText = "", headers } = {}) {
		super();

		if (!Number.isInteger(status) || status < 200 || status > 599) {
			throw new RangeError("The status must be from 200 to 599");
		}

		this.status = status;
		this.statusText = String(statusText);
		this.headers = new Headers(headers);
		this.type = "default";
		this.url = "";
		this.redirected = false;
		this._open(body, this.headers);
	}

	get ok() {
		return this.status >= 200 && this.status < 300;
	}

	clone() {
		const copy = new Response(this._copy(), this);

		return Object.assign(copy, { type: this.type, url: this.url, redirected: this.redirected });
	}

	static json(value, init = {}) {
		const headers = new Headers(init.headers);

		if (!headers.has("content-type")) {
			headers.set("content-type", "application/json");
		}

		return new Response(JSON.stringify(value), { ...init, headers });
	}

	static error() {
		const response = new Response();

		return Object.assign(response, { type: "error", status: 0 });
	}

	static redirect(url, status = 302) {
		return new Response(null, { status, headers: { location: new URL(url).href } });
	}

	get [Symbol.toStringTag]() {
		return "Response";
	}
}

install({ Blob, File, FormData, Headers, Request, Response });
