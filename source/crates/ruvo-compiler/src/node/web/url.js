// WHATWG の規則に沿った URL と URLSearchParams を用意する。
import { install } from "ruvo-web:install";

/** 既定のポートを持つ、区切りの `//` が必要な形式。 */
const SPECIAL = { "http:": "80", "https:": "443", "ws:": "80", "wss:": "443", "ftp:": "21", "file:": "" };
const USER = /[\x00-\x20"#<>?`{}/:;=@[\\\]^|\x7f-\uffff]/;
const PATH = /[\x00-\x20"#<>?`{}^\x7f-\uffff]/;
const QUERY = /[\x00-\x20"#<>\x7f-\uffff]/;
const SPECIAL_QUERY = /[\x00-\x20"#<>'\x7f-\uffff]/;
const HASH = /[\x00-\x20"<>`\x7f-\uffff]/;
const OPAQUE = /[\x00-\x1f\x7f-\uffff]/;
/** ホスト名に使えない文字。 */
const FORBIDDEN = /[\x00-\x20#%/:<>?@[\\\]^|\x7f]/;

/** 対象の文字だけを、UTF-8 の `%XX` にする。 */
function encode(text, pattern) {
	let result = "";

	for (const character of text) {
		const safe = /^[\ud800-\udfff]$/.test(character) ? "\ufffd" : character;

		result += pattern.test(safe)
			? (encodeURIComponent(safe) === safe ? hex(safe) : encodeURIComponent(safe))
			: safe;
	}

	return result;
}

/** encodeURIComponent が残す ASCII の記号を `%XX` にする。 */
function hex(character) {
	return `%${character.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")}`;
}

/** `%XX` を UTF-8 として戻す。読めない並びは U+FFFD にする。 */
function decode(text) {
	try {
		return decodeURIComponent(text.replace(/%(?![0-9a-f]{2})/gi, "%25"));
	} catch {
		// 正しい並びだけを戻し、残りのバイトは置き換える。
		return text.replace(/(?:%[0-9a-f]{2})+/gi, (run) => {
			let result = "";

			for (let at = 0; at < run.length;) {
				let size = 12;

				for (; size > 0; size -= 3) {
					try {
						const part = run.slice(at, at + size);
						const character = decodeURIComponent(part);

						if ([...character].length === 1) {
							result += character;
							at += part.length;
							break;
						}
					} catch {
						// 短い並びでもう一度試す。
					}
				}

				if (size === 0) {
					result += "\ufffd";
					at += 3;
				}
			}

			return result;
		});
	}
}

/** ASCII 以外を含むラベルを Punycode にする (RFC 3492)。 */
function punycode(label) {
	const input = Array.from(label, (character) => character.codePointAt(0));
	const basic = input.filter((code) => code < 0x80);
	let output = String.fromCharCode(...basic) + (basic.length ? "-" : "");
	let code = 128;
	let delta = 0;
	let bias = 72;
	let handled = basic.length;

	while (handled < input.length) {
		const next = Math.min(...input.filter((value) => value >= code));

		delta += (next - code) * (handled + 1);
		code = next;

		for (const value of input) {
			delta += value < code ? 1 : 0;

			if (value !== code) {
				continue;
			}

			let rest = delta;

			for (let base = 36; ; base += 36) {
				const limit = base <= bias ? 1 : base >= bias + 26 ? 26 : base - bias;

				if (rest < limit) {
					break;
				}

				const digit = limit + ((rest - limit) % (36 - limit));

				output += digit.toString(36).replace(/./, letter);
				rest = Math.floor((rest - limit) / (36 - limit));
			}

			output += rest.toString(36).replace(/./, letter);
			delta = handled === basic.length ? Math.floor(delta / 700) : delta >> 1;
			delta += Math.floor(delta / (handled + 1));
			bias = 0;

			for (; delta > 455; bias += 36) {
				delta = Math.floor(delta / 35);
			}

			bias += Math.floor((36 * delta) / (delta + 38));
			delta = 0;
			handled++;
		}

		delta++;
		code++;
	}

	return `xn--${output}`;
}

/** 36 進の数字を、a から始まる Punycode の数字に直す。 */
function letter(digit) {
	return "abcdefghijklmnopqrstuvwxyz0123456789"[parseInt(digit, 36)];
}

/** IPv4 の各部分は 8 進と 16 進でも書ける。数でなければ null。 */
function ipv4(host) {
	const parts = host.replace(/\.$/, "").split(".");

	if (!/^(?:\d+|0x[0-9a-f]*)$/i.test(parts[parts.length - 1])) {
		return null;
	}

	const numbers = parts.map((part) =>
		/^0x[0-9a-f]*$/i.test(part) ? parseInt(part.slice(2) || "0", 16)
			: /^0[0-7]+$/.test(part) ? parseInt(part, 8)
			: /^(?:0|[1-9]\d*)$/.test(part) ? Number(part) : NaN);
	const last = numbers.pop();

	if (parts.length > 4 || numbers.some((number) => !(number < 256)) || !(last < 256 ** (4 - numbers.length))) {
		throw new TypeError("Invalid URL");
	}

	const value = numbers.reduce((sum, number, index) => sum + number * 256 ** (3 - index), last);

	return [24, 16, 8, 0].map((shift) => Math.floor(value / 2 ** shift) % 256).join(".");
}

/** IPv6 を、最も長い 0 の並びを省いた形にそろえる。 */
function ipv6(text) {
	let source = text;
	const tail = /(?:^|:)(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(source);

	if (tail) {
		const numbers = tail.slice(1).map(Number);

		if (numbers.some((number) => number > 255)) {
			throw new TypeError("Invalid URL");
		}

		source = source.slice(0, source.lastIndexOf(":") + 1)
			+ `${(numbers[0] * 256 + numbers[1]).toString(16)}:${(numbers[2] * 256 + numbers[3]).toString(16)}`;
	}

	const halves = source.split("::");
	const lists = halves.map((half) => (half ? half.split(":") : []));
	const count = lists.reduce((sum, list) => sum + list.length, 0);

	if (halves.length > 2 || (halves.length === 1 ? count !== 8 : count > 7)
		|| lists.flat().some((part) => !/^[0-9a-f]{1,4}$/i.test(part))) {
		throw new TypeError("Invalid URL");
	}

	const words = [...lists[0], ...Array(8 - count).fill("0"), ...(lists[1] ?? [])]
		.map((part) => parseInt(part, 16));
	let best = { start: -1, length: 1 };

	for (let start = 0; start < 8; start++) {
		let end = start;

		while (words[end] === 0) {
			end++;
		}

		if (end - start > best.length) {
			best = { start, length: end - start };
		}
	}

	const show = (list) => list.map((word) => word.toString(16)).join(":");

	return best.start < 0 ? `[${show(words)}]`
		: `[${show(words.slice(0, best.start))}::${show(words.slice(best.start + best.length))}]`;
}

/** ホスト名を小文字にし、IP アドレスと日本語などの名前を決まった形にする。 */
function parseHost(source, special) {
	if (source.startsWith("[")) {
		if (!source.endsWith("]")) {
			throw new TypeError("Invalid URL");
		}

		return ipv6(source.slice(1, -1));
	}

	if (!special) {
		if (FORBIDDEN.test(source.replace(/%/g, ""))) {
			throw new TypeError("Invalid URL");
		}

		return encode(source, OPAQUE);
	}

	const host = decode(source).normalize("NFKC").toLowerCase().replace(/\u00ad/g, "")
		.replace(/[\u3002\uff0e\uff61]/g, ".")
		.split(".")
		.map((label) => (/[^\x00-\x7f]/.test(label) ? punycode(label) : label))
		.join(".");

	if (!host || FORBIDDEN.test(host)) {
		throw new TypeError("Invalid URL");
	}

	return ipv4(host) ?? host;
}

/** `.` と `..` をたどる。`%2e` も点とみなす。 */
function resolvePath(base, source, special, isFile) {
	const path = [...base];
	const parts = source.split(special ? /[/\\]/ : "/");

	parts.forEach((part, index) => {
		const plain = part.replace(/%2e/gi, ".");
		const last = index === parts.length - 1;

		if (plain === "..") {
			// `C:` のようなドライブは消さない。
			if (!(isFile && path.length === 1 && /^[a-z]:$/i.test(path[0]))) {
				path.pop();
			}
		} else if (plain !== ".") {
			path.push(encode(part, PATH));
		}

		if (last && (plain === ".." || plain === ".")) {
			path.push("");
		}
	});

	return path;
}

/** `user:password@host:port` を分ける。 */
function parseAuthority(record, source) {
	const at = source.lastIndexOf("@");
	const special = record.protocol in SPECIAL;

	if (at >= 0) {
		const user = source.slice(0, at);
		const colon = user.indexOf(":");

		record.username = encode(colon < 0 ? user : user.slice(0, colon), USER);
		record.password = colon < 0 ? "" : encode(user.slice(colon + 1), USER);
	}

	const [, host, port = ""] = /^(\[[^\]]*\]|[^:]*)(?::(.*))?$/s.exec(source.slice(at + 1)) ?? [];

	if (host === undefined || (!host && (special || at >= 0 || port))) {
		throw new TypeError("Invalid URL");
	}

	record.host = host ? parseHost(host, special) : "";
	setPort(record, port);
}

/** 既定のポートは省く。 */
function setPort(record, port) {
	if (!/^\d*$/.test(port) || Number(port) > 65535) {
		throw new TypeError("Invalid URL");
	}

	const value = port === "" ? "" : String(Number(port));

	record.port = value === SPECIAL[record.protocol] ? "" : value;
}

/** 文字列を部分に分ける。`base` は解析済みの部分。 */
function parse(input, base) {
	let rest = input.replace(/^[\x00-\x20]+|[\x00-\x20]+$/g, "").replace(/[\t\n\r]/g, "");
	const record = {
		protocol: "", username: "", password: "", host: null, port: "", path: [], opaque: null,
		query: null, hash: null,
	};
	const hashAt = rest.indexOf("#");

	if (hashAt >= 0) {
		record.hash = encode(rest.slice(hashAt + 1), HASH);
		rest = rest.slice(0, hashAt);
	}

	const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(rest);
	let after = rest;

	if (scheme) {
		record.protocol = `${scheme[1].toLowerCase()}:`;
		after = rest.slice(scheme[0].length);
	}

	let special = record.protocol in SPECIAL;
	// `https:path` は、同じ形式の基準があれば相対とみなす。
	const relative = !scheme
		|| (special && record.protocol === base?.protocol && !/^[/\\]/.test(after));

	if (relative && !base) {
		throw new TypeError("Invalid URL");
	}

	if (relative) {
		record.protocol = base.protocol;
		special = record.protocol in SPECIAL;
	}

	const queryAt = after.indexOf("?");

	if (queryAt >= 0) {
		record.query = encode(after.slice(queryAt + 1), special ? SPECIAL_QUERY : QUERY);
		after = after.slice(0, queryAt);
	}

	if (relative && base.opaque !== null) {
		if (after || record.query !== null || record.hash === null) {
			throw new TypeError("Invalid URL");
		}

		return { ...base, hash: record.hash };
	}

	const isFile = record.protocol === "file:";
	const slashes = special ? /^[/\\]{2}/ : /^\/\//;

	if (slashes.test(after) || (special && !isFile && !relative)) {
		// `https:/a` や `https:///a` も `https://a` と読む。file だけは区切りの数を守る。
		const body = special && !isFile ? after.replace(/^[/\\]+/, "") : after.slice(2);
		const end = body.search(special ? /[/\\]/ : /\//);
		const authority = end < 0 ? body : body.slice(0, end);

		if (isFile && /^[a-z][:|]$/i.test(authority)) {
			record.host = "";
			after = `/${body}`;
		} else {
			if (isFile && !authority) {
				record.host = "";
			} else {
				parseAuthority(record, authority);
			}

			record.host = isFile && record.host === "localhost" ? "" : record.host;
			after = end < 0 ? "" : body.slice(end);
		}

		record.path = after || special ? resolvePath([], after.slice(1), special, isFile) : [];
	} else if (relative) {
		const { username, password, host, port } = base;

		Object.assign(record, { username, password, host, port });

		if (!after) {
			record.path = base.path;
			record.query ??= base.query;
		} else if (special ? /^[/\\]/.test(after) : after.startsWith("/")) {
			record.path = resolvePath([], after.slice(1), special, isFile);
		} else {
			record.path = resolvePath(base.path.slice(0, -1), after, special, isFile);
		}
	} else if (after.startsWith("/") || isFile) {
		record.host = isFile ? "" : null;
		record.path = resolvePath([], after.replace(/^[/\\]/, ""), special, isFile);
	} else {
		record.opaque = encode(after, OPAQUE);
	}

	return record;
}

/** `application/x-www-form-urlencoded` の一項目を書く。 */
function formEncode(text) {
	return encodeURIComponent(text.replace(/[\ud800-\udbff][\udc00-\udfff]|[\ud800-\udfff]/g,
		(found) => (found.length === 2 ? found : "\ufffd")))
		.replace(/[!'()~]/g, hex)
		.replace(/%20/g, "+");
}

/** `a=1&b=2` を名前と値の組にする。 */
function formParse(text) {
	return text.split("&").filter(Boolean).map((item) => {
		const at = item.indexOf("=");
		const parts = at < 0 ? [item, ""] : [item.slice(0, at), item.slice(at + 1)];

		return parts.map((part) => decode(part.replace(/\+/g, " ")));
	});
}

class URLSearchParams {
	#items = [];
	/** 変更を URL に伝える処理。 */
	#update = null;

	/** 文字列、組の並び、オブジェクトを受け取る。 */
	constructor(init = "") {
		if (typeof init === "object" && init !== null) {
			const items = typeof init[Symbol.iterator] === "function" ? [...init] : Object.entries(init);

			this.#items = items.map((item) => {
				const pair = [...item];

				if (pair.length !== 2) {
					throw new TypeError("Each query pair must have a name and a value");
				}

				return pair.map(String);
			});
		} else {
			this.#items = formParse(String(init).replace(/^\?/, ""));
		}
	}

	/** URL の `searchParams` として結び付ける。 */
	static link(update) {
		const params = new URLSearchParams();

		params.#update = update;
		return params;
	}

	/** URL の側の変更を反映する。 */
	static reset(params, query) {
		params.#items = formParse(query);
	}

	#changed() {
		this.#update?.(this.toString());
	}

	get size() {
		return this.#items.length;
	}

	append(name, value) {
		this.#items.push([String(name), String(value)]);
		this.#changed();
	}

	delete(name, value) {
		this.#items = this.#items.filter((item) =>
			item[0] !== String(name) || (value !== undefined && item[1] !== String(value)));
		this.#changed();
	}

	get(name) {
		return this.#items.find((item) => item[0] === String(name))?.[1] ?? null;
	}

	getAll(name) {
		return this.#items.filter((item) => item[0] === String(name)).map((item) => item[1]);
	}

	has(name, value) {
		return this.#items.some((item) =>
			item[0] === String(name) && (value === undefined || item[1] === String(value)));
	}

	/** 最初の一つを置き換え、同じ名前の残りを除く。 */
	set(name, value) {
		const found = this.#items.find((item) => item[0] === String(name));

		if (found) {
			found[1] = String(value);
			this.#items = this.#items.filter((item) => item === found || item[0] !== String(name));
		} else {
			this.#items.push([String(name), String(value)]);
		}

		this.#changed();
	}

	sort() {
		this.#items.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
		this.#changed();
	}

	forEach(callback, self) {
		for (const [name, value] of this) {
			callback.call(self, value, name, this);
		}
	}

	*entries() {
		for (let index = 0; index < this.#items.length; index++) {
			yield [...this.#items[index]];
		}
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

	toString() {
		return this.#items.map((item) => item.map(formEncode).join("=")).join("&");
	}

	get [Symbol.toStringTag]() {
		return "URLSearchParams";
	}
}

const { link, reset } = URLSearchParams;

delete URLSearchParams.link;
delete URLSearchParams.reset;

class URL {
	#record;
	#params;

	constructor(input, base) {
		this.#record = parse(String(input), base === undefined ? undefined : parse(String(base)));
		this.#params = link((query) => { this.#record.query = query || null; });
		reset(this.#params, this.#record.query ?? "");
	}

	static canParse(input, base) {
		return URL.parse(input, base) !== null;
	}

	static parse(input, base) {
		try {
			return new URL(input, base);
		} catch {
			return null;
		}
	}

	/** 端末のファイルを指す一時的な URL は作れない。 */
	static createObjectURL() {
		throw new TypeError("URL.createObjectURL is not available in Ruvo");
	}

	static revokeObjectURL() {}

	get href() {
		const { protocol, username, password, host, path, opaque, query, hash } = this.#record;
		const user = username || password ? `${username}${password ? `:${password}` : ""}@` : "";
		// ホストがなく `//` で始まるパスは、読み直したときにホストと区別できるようにする。
		const start = host !== null ? `//${user}${this.host}`
			: opaque === null && path.length > 1 && path[0] === "" ? "/." : "";

		return `${protocol}${start}${this.pathname}${query === null ? "" : `?${query}`}`
			+ (hash === null ? "" : `#${hash}`);
	}

	set href(value) {
		this.#record = parse(String(value));
		reset(this.#params, this.#record.query ?? "");
	}

	get origin() {
		const { protocol } = this.#record;

		// `blob:` は、中に書いた https の URL と同じ出どころになる。
		if (protocol === "blob:") {
			const inner = URL.parse(this.pathname);

			return inner && /^https?:$/.test(inner.protocol) ? inner.origin : "null";
		}

		return protocol in SPECIAL && protocol !== "file:" ? `${protocol}//${this.host}` : "null";
	}

	get protocol() {
		return this.#record.protocol;
	}

	set protocol(value) {
		const name = /^([a-z][a-z0-9+.-]*)(?::|$)/i.exec(String(value))?.[1].toLowerCase();

		if (name && (`${name}:` in SPECIAL) === (this.#record.protocol in SPECIAL)) {
			this.#record.protocol = `${name}:`;
			setPort(this.#record, this.#record.port);
		}
	}

	get username() {
		return this.#record.username;
	}

	set username(value) {
		if (this.#record.host) {
			this.#record.username = encode(String(value), USER);
		}
	}

	get password() {
		return this.#record.password;
	}

	set password(value) {
		if (this.#record.host) {
			this.#record.password = encode(String(value), USER);
		}
	}

	get host() {
		const { host, port } = this.#record;

		return `${host ?? ""}${port ? `:${port}` : ""}`;
	}

	set host(value) {
		const [, name, port] = /^(\[[^\]]*\]|[^:/?#\\]*)(?::(\d*))?/.exec(String(value));

		this.hostname = name;

		if (port) {
			this.port = port;
		}
	}

	get hostname() {
		return this.#record.host ?? "";
	}

	/** 正しくない名前は無視する。 */
	set hostname(value) {
		if (this.#record.opaque === null) {
			try {
				this.#record.host = parseHost(String(value), this.#record.protocol in SPECIAL);
			} catch {
				// 標準の動作に合わせ、元の値を残す。
			}
		}
	}

	get port() {
		return this.#record.port;
	}

	set port(value) {
		const port = /^\d*/.exec(String(value))[0];

		if (this.#record.host && (port || value === "") && Number(port) <= 65535) {
			setPort(this.#record, port);
		}
	}

	get pathname() {
		const { path, opaque } = this.#record;

		return opaque ?? path.map((part) => `/${part}`).join("");
	}

	set pathname(value) {
		const { protocol, opaque } = this.#record;

		if (opaque === null) {
			const special = protocol in SPECIAL;
			const path = String(value).replace(special ? /^[/\\]/ : /^\//, "");

			this.#record.path = resolvePath([], path, special, protocol === "file:");
		}
	}

	get search() {
		return this.#record.query ? `?${this.#record.query}` : "";
	}

	set search(value) {
		const query = String(value).replace(/^\?/, "");
		const pattern = this.#record.protocol in SPECIAL ? SPECIAL_QUERY : QUERY;

		this.#record.query = query ? encode(query, pattern) : null;
		reset(this.#params, this.#record.query ?? "");
	}

	get searchParams() {
		return this.#params;
	}

	get hash() {
		return this.#record.hash ? `#${this.#record.hash}` : "";
	}

	set hash(value) {
		const hash = String(value).replace(/^#/, "");

		this.#record.hash = hash ? encode(hash, HASH) : null;
	}

	toString() {
		return this.href;
	}

	toJSON() {
		return this.href;
	}

	get [Symbol.toStringTag]() {
		return "URL";
	}
}

install({ URL, URLSearchParams });
