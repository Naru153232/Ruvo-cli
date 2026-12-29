// Node.js の buffer。Uint8Array に、文字列との変換と数値の読み書きを足す。
"use strict";
require("ruvo-web:text");

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { ignoreBOM: true });

/** 符号化の名前をそろえる。知らない名前は undefined。 */
function normalize(encoding) {
	const name = String(encoding ?? "utf8").toLowerCase();

	return {
		utf8: "utf8", "utf-8": "utf8", hex: "hex", base64: "base64", base64url: "base64url",
		ascii: "ascii", latin1: "latin1", binary: "latin1",
		ucs2: "utf16le", "ucs-2": "utf16le", utf16le: "utf16le", "utf-16le": "utf16le",
	}[name];
}

/** 文字列をバイト列にする。 */
function encode(text, encoding) {
	switch (normalize(encoding)) {
		case "utf8":
			return encoder.encode(text);
		case "hex": {
			const pairs = /^(?:[0-9a-f]{2})*/i.exec(text)[0].match(/../g) ?? [];

			return Uint8Array.from(pairs, (pair) => parseInt(pair, 16));
		}
		case "base64":
		case "base64url": {
			const plain = text.replace(/=.*$/s, "").replace(/-/g, "+").replace(/_/g, "/")
				.replace(/[^A-Za-z0-9+/]/g, "");
			const units = atob(plain.length % 4 === 1 ? plain.slice(0, -1) : plain);

			return Uint8Array.from({ length: units.length }, (_, index) => units.charCodeAt(index));
		}
		case "ascii":
		case "latin1":
			return Uint8Array.from({ length: text.length }, (_, index) => text.charCodeAt(index));
		case "utf16le": {
			const bytes = new Uint8Array(text.length * 2);

			for (let index = 0; index < text.length; index++) {
				bytes[index * 2] = text.charCodeAt(index);
				bytes[index * 2 + 1] = text.charCodeAt(index) >> 8;
			}

			return bytes;
		}
		default:
			throw new TypeError(`Unknown encoding: ${encoding}`);
	}
}

/** 同じメモリを見るバイト列を Buffer にする。 */
function wrap(bytes) {
	return Object.setPrototypeOf(bytes, Buffer.prototype);
}

/** 古い書き方の `new Buffer(値)` も受け付ける。 */
function Buffer(value, encoding, length) {
	return typeof value === "number" ? wrap(new Uint8Array(value)) : Buffer.from(value, encoding, length);
}

Object.setPrototypeOf(Buffer, Uint8Array);
Object.setPrototypeOf(Buffer.prototype, Uint8Array.prototype);

/** 文字列、配列、ArrayBuffer、ほかの Buffer から作る。ArrayBuffer だけはメモリを共有する。 */
Buffer.from = function (value, encoding, length) {
	if (typeof value === "string") {
		return wrap(encode(value, encoding));
	}

	if (value instanceof ArrayBuffer
		|| (typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer)) {
		return wrap(new Uint8Array(value, encoding, length));
	}

	if (value !== null && typeof value === "object") {
		if (ArrayBuffer.isView(value) || Array.isArray(value)) {
			return wrap(Uint8Array.from(value));
		}

		if (value.type === "Buffer" && Array.isArray(value.data)) {
			return wrap(Uint8Array.from(value.data));
		}

		const primitive = value.valueOf?.();

		if (primitive !== null && primitive !== undefined && primitive !== value) {
			return Buffer.from(primitive, encoding, length);
		}

		if (typeof value.length === "number") {
			return wrap(Uint8Array.from(value));
		}
	}

	throw new TypeError("The first argument must be a string, Buffer, ArrayBuffer, Array or array-like object");
};
Buffer.of = (...items) => wrap(Uint8Array.from(items));
Buffer.alloc = (size, fill, encoding) => {
	const buffer = wrap(new Uint8Array(size));

	return fill === undefined ? buffer : buffer.fill(fill, encoding);
};
Buffer.allocUnsafe = Buffer.allocUnsafeSlow = (size) => wrap(new Uint8Array(size));
Buffer.isBuffer = (value) => value instanceof Buffer;
Buffer.isEncoding = (name) => typeof name === "string" && normalize(name) !== undefined;
Buffer.byteLength = (value, encoding) => {
	if (typeof value !== "string") {
		return value.byteLength;
	}

	// Node.js と同じく、正しい並びかは確かめずに長さから求める。
	switch (normalize(encoding)) {
		case "hex":
			return value.length >>> 1;
		case "base64":
		case "base64url":
			return (value.replace(/={1,2}$/, "").length * 3) >>> 2;
		default:
			return encode(value, encoding).length;
	}
};
Buffer.compare = (a, b) => {
	const size = Math.min(a.length, b.length);

	for (let index = 0; index < size; index++) {
		if (a[index] !== b[index]) {
			return a[index] < b[index] ? -1 : 1;
		}
	}

	return Math.sign(a.length - b.length);
};
Buffer.concat = (list, length = list.reduce((sum, item) => sum + item.length, 0)) => {
	const result = Buffer.alloc(length);
	let at = 0;

	for (const item of list) {
		if (at >= length) {
			break;
		}

		result.set(item.subarray(0, length - at), at);
		at += item.length;
	}

	return result;
};
Buffer.poolSize = 8192;

const methods = {
	/** 指定した範囲を文字列にする。 */
	toString(encoding, start = 0, end = this.length) {
		const part = Uint8Array.prototype.subarray.call(
			new Uint8Array(this.buffer, this.byteOffset, this.length), Math.max(0, start), Math.max(0, end),
		);
		const units = (map) => {
			let text = "";

			for (let at = 0; at < part.length; at += 8192) {
				text += String.fromCharCode.apply(null, map(part.subarray(at, at + 8192)));
			}

			return text;
		};

		switch (normalize(encoding)) {
			case "utf8":
				return decoder.decode(part);
			case "hex":
				return Array.from(part, (byte) => byte.toString(16).padStart(2, "0")).join("");
			case "base64":
				return btoa(units((bytes) => bytes));
			case "base64url":
				return btoa(units((bytes) => bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
			case "ascii":
				return units((bytes) => bytes.map((byte) => byte & 0x7f));
			case "latin1":
				return units((bytes) => bytes);
			case "utf16le":
				return units((bytes) => Uint16Array.from({ length: bytes.length >> 1 },
					(_, index) => bytes[index * 2] | (bytes[index * 2 + 1] << 8)));
			default:
				throw new TypeError(`Unknown encoding: ${encoding}`);
		}
	},
	toLocaleString(encoding, start, end) {
		return this.toString(encoding, start, end);
	},
	toJSON() {
		return { type: "Buffer", data: Array.from(this) };
	},
	equals(other) {
		return Buffer.compare(this, other) === 0;
	},
	compare(target, targetStart, targetEnd, start, end) {
		return Buffer.compare(this.subarray(start, end), target.subarray(targetStart, targetEnd));
	},
	/** Uint8Array と違い、slice も同じメモリを見る。 */
	slice(start, end) {
		return this.subarray(start, end);
	},
	subarray(start, end) {
		return wrap(new Uint8Array(this.buffer, this.byteOffset, this.length).subarray(start, end));
	},
	copy(target, targetStart = 0, start = 0, end = this.length) {
		const part = this.subarray(start, Math.min(end, start + Math.max(0, target.length - targetStart)));

		target.set(part, targetStart);
		return part.length;
	},
	/** 入り切るところまで書く。UTF-8 では文字の途中で切らない。 */
	write(text, offset, length, encoding) {
		if (typeof offset === "string") {
			return this.write(text, 0, undefined, offset);
		}

		if (typeof length === "string") {
			return this.write(text, offset, undefined, length);
		}

		const start = offset ?? 0;
		const room = this.subarray(start, start + (length ?? this.length));

		if (normalize(encoding) === "utf8") {
			return encoder.encodeInto(String(text), room).written;
		}

		const bytes = encode(String(text), encoding).subarray(0, room.length);

		room.set(bytes);
		return bytes.length;
	},
	fill(value, start, end, encoding) {
		if (typeof start === "string") {
			return this.fill(value, 0, this.length, start);
		}

		if (typeof end === "string") {
			return this.fill(value, start, this.length, end);
		}

		if (typeof value === "number" || typeof value === "boolean") {
			return Uint8Array.prototype.fill.call(this, value, start, end);
		}

		const pattern = typeof value === "string" ? encode(value, encoding) : value;

		for (let at = start ?? 0, index = 0; at < (end ?? this.length); at++, index++) {
			this[at] = pattern.length ? pattern[index % pattern.length] : 0;
		}

		return this;
	},
	indexOf(value, from = 0, encoding) {
		return search(this, value, from, encoding, 1);
	},
	lastIndexOf(value, from = this.length, encoding) {
		return search(this, value, from, encoding, -1);
	},
	includes(value, from, encoding) {
		return this.indexOf(value, from, encoding) >= 0;
	},
	readUIntBE(at, size) {
		return integer(this, at, size, false);
	},
	readUIntLE(at, size) {
		return integer(this, at, size, true);
	},
	readIntBE(at, size) {
		return signed(integer(this, at, size, false), size);
	},
	readIntLE(at, size) {
		return signed(integer(this, at, size, true), size);
	},
	writeUIntBE(value, at, size) {
		return store(this, value, at, size, false);
	},
	writeUIntLE(value, at, size) {
		return store(this, value, at, size, true);
	},
	writeIntBE(value, at, size) {
		return store(this, value, at, size, false);
	},
	writeIntLE(value, at, size) {
		return store(this, value, at, size, true);
	},
};

/** `step` の向きに、同じ並びを探す。 */
function search(buffer, value, from, encoding, step) {
	const start = typeof from === "string" ? undefined : from;
	const pattern = typeof value === "number" ? [value & 0xff]
		: typeof value === "string" ? encode(value, typeof from === "string" ? from : encoding) : value;
	const last = buffer.length - pattern.length;
	let at = start ?? (step > 0 ? 0 : buffer.length);

	at = Math.min(at < 0 ? at + buffer.length : at, step > 0 ? buffer.length : last);

	for (at = step > 0 ? Math.max(0, at) : at; at >= 0 && at <= last; at += step) {
		let index = 0;

		while (index < pattern.length && buffer[at + index] === pattern[index]) {
			index++;
		}

		if (index === pattern.length) {
			return at;
		}
	}

	return -1;
}

/** 範囲の外を読み書きする指定を断る。 */
function check(buffer, at, size) {
	if (!Number.isInteger(at) || at < 0 || at + size > buffer.length) {
		throw new RangeError("The value of \"offset\" is out of range");
	}
}

/** 1 から 6 バイトの整数を読む。 */
function integer(buffer, at, size, little) {
	check(buffer, at, size);
	let value = 0;

	for (let index = 0; index < size; index++) {
		value = value * 256 + buffer[at + (little ? size - 1 - index : index)];
	}

	return value;
}

/** 最上位のビットを符号とみなす。 */
function signed(value, size) {
	return value >= 2 ** (size * 8 - 1) ? value - 2 ** (size * 8) : value;
}

/** 1 から 6 バイトの整数を書き、次の位置を返す。 */
function store(buffer, value, at, size, little) {
	check(buffer, at, size);
	let rest = value < 0 ? value + 2 ** (size * 8) : value;

	for (let index = 0; index < size; index++) {
		buffer[at + (little ? index : size - 1 - index)] = rest % 256;
		rest = Math.floor(rest / 256);
	}

	return at + size;
}

/** DataView の型ごとの読み書きを、Node.js の名前で足す。 */
for (const [name, type, size] of [
	["UInt8", "Uint8", 1], ["Int8", "Int8", 1], ["UInt16", "Uint16", 2], ["Int16", "Int16", 2],
	["UInt32", "Uint32", 4], ["Int32", "Int32", 4], ["Float", "Float32", 4], ["Double", "Float64", 8],
	["BigUInt64", "BigUint64", 8], ["BigInt64", "BigInt64", 8],
]) {
	for (const order of size === 1 ? [""] : ["LE", "BE"]) {
		const view = (buffer) => new DataView(buffer.buffer, buffer.byteOffset, buffer.length);

		methods[`read${name}${order}`] = function (at = 0) {
			check(this, at, size);
			return view(this)[`get${type}`](at, order === "LE");
		};
		methods[`write${name}${order}`] = function (value, at = 0) {
			check(this, at, size);
			view(this)[`set${type}`](at, value, order === "LE");
			return at + size;
		};
	}
}

/** `swap16` など、`size` バイトごとに並びを逆にする。 */
for (const size of [2, 4, 8]) {
	methods[`swap${size * 8}`] = function () {
		for (let at = 0; at + size <= this.length; at += size) {
			new Uint8Array(this.buffer, this.byteOffset + at, size).reverse();
		}

		return this;
	};
}

for (const [name, value] of Object.entries(methods)) {
	Object.defineProperty(Buffer.prototype, name, { value, writable: true, configurable: true });

	// `readUint8` のように、小文字の i でも呼べる。
	if (name.includes("UInt")) {
		Object.defineProperty(Buffer.prototype, name.replace("UInt", "Uint"), {
			value, writable: true, configurable: true,
		});
	}
}

Object.defineProperty(Buffer.prototype, "parent", {
	get() {
		return this.buffer;
	},
});

module.exports = {
	Buffer,
	SlowBuffer: Buffer,
	kMaxLength: 0x7fffffff,
	constants: { MAX_LENGTH: 0x7fffffff, MAX_STRING_LENGTH: 0x1fffffe8 },
	INSPECT_MAX_BYTES: 50,
	atob: (text) => atob(text),
	btoa: (text) => btoa(text),
};
