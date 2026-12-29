// Node.js の string_decoder。分けて届くバイト列を、文字の途中で切らずに文字列にする。
"use strict";
require("ruvo-web:text");
const { Buffer } = require("ruvo-node:buffer");

class StringDecoder {
	#decoder = null;
	/** Base64 で、まだ 3 バイトにそろわない残り。 */
	#rest = Buffer.alloc(0);

	constructor(encoding = "utf8") {
		if (!Buffer.isEncoding(encoding)) {
			throw new TypeError(`Unknown encoding: ${encoding}`);
		}

		this.encoding = encoding.toLowerCase().replace("utf-8", "utf8");

		if (/^(?:utf8|ucs-?2|utf-?16le)$/.test(this.encoding)) {
			this.#decoder = new TextDecoder(this.encoding === "utf8" ? "utf-8" : "utf-16le", { ignoreBOM: true });
		}
	}

	write(chunk) {
		if (typeof chunk === "string") {
			return chunk;
		}

		if (this.#decoder) {
			return this.#decoder.decode(chunk, { stream: true });
		}

		const all = Buffer.concat([this.#rest, chunk]);
		const size = this.encoding.startsWith("base64") ? all.length - (all.length % 3) : all.length;

		this.#rest = all.subarray(size);
		return all.toString(this.encoding, 0, size);
	}

	end(chunk) {
		const text = chunk ? this.write(chunk) : "";
		const rest = this.#decoder ? this.#decoder.decode() : this.#rest.toString(this.encoding);

		this.#rest = Buffer.alloc(0);
		return text + rest;
	}
}

module.exports = { StringDecoder };
