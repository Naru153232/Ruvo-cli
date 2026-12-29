// 文字とバイト列の変換。TextEncoder、TextDecoder、atob、btoa を用意する。
import { failure, install } from "ruvo-web:install";

/** 一度に文字列へ直す文字数。引数の数の上限を超えないようにする。 */
const CHUNK = 8192;
const LABELS = {
	"utf-8": "utf-8", utf8: "utf-8", "unicode-1-1-utf-8": "utf-8",
	"utf-16": "utf-16le", "utf-16le": "utf-16le", "ucs-2": "utf-16le", "utf-16be": "utf-16be",
	ascii: "windows-1252", "us-ascii": "windows-1252", latin1: "windows-1252",
	"iso-8859-1": "windows-1252", "windows-1252": "windows-1252",
};
/** windows-1252 の 0x80 から 0x9f に当たる文字。 */
const HIGH = "€\x81‚ƒ„…†‡ˆ‰Š‹Œ\x8dŽ\x8f\x90‘’“”•–—˜™š›œ\x9džŸ";
const DIGITS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** 渡された値と同じメモリを見るバイト列を返す。 */
function view(input) {
	if (input === undefined) {
		return new Uint8Array(0);
	}

	return ArrayBuffer.isView(input)
		? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
		: new Uint8Array(input);
}

/** 文字の番号の並びを文字列にする。 */
function join(units) {
	let text = "";

	for (let at = 0; at < units.length; at += CHUNK) {
		text += String.fromCharCode.apply(null, units.slice(at, at + CHUNK));
	}

	return text;
}

class TextEncoder {
	/** いつも UTF-8 で書き出す。 */
	get encoding() {
		return "utf-8";
	}

	/** 文字列を UTF-8 のバイト列にする。 */
	encode(input = "") {
		const text = String(input);
		const bytes = new Uint8Array(text.length * 3);
		const { written } = this.encodeInto(text, bytes);

		return bytes.slice(0, written);
	}

	/** 入り切る文字までを `target` に書く。孤立したサロゲートは U+FFFD にする。 */
	encodeInto(input, target) {
		const text = String(input);
		let read = 0;
		let written = 0;

		while (read < text.length) {
			let code = text.charCodeAt(read);
			let units = 1;

			if (code >= 0xd800 && code <= 0xdfff) {
				const next = text.charCodeAt(read + 1);

				if (code <= 0xdbff && next >= 0xdc00 && next <= 0xdfff) {
					code = 0x10000 + ((code - 0xd800) << 10) + (next - 0xdc00);
					units = 2;
				} else {
					code = 0xfffd;
				}
			}

			const size = code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;

			if (written + size > target.length) {
				break;
			}

			if (size === 1) {
				target[written] = code;
			} else {
				target[written] = [0, 0, 0xc0, 0xe0, 0xf0][size] | (code >> (6 * (size - 1)));

				for (let index = 1; index < size; index++) {
					target[written + index] = 0x80 | ((code >> (6 * (size - 1 - index))) & 0x3f);
				}
			}

			read += units;
			written += size;
		}

		return { read, written };
	}
}

class TextDecoder {
	#fatal;
	#ignoreBom;
	#encoding;
	/** 分けて渡されたときに、まだ文字にできないバイト。 */
	#rest = [];
	#started = false;

	/** 対応するのは UTF-8、UTF-16、Latin-1 (windows-1252)。 */
	constructor(label = "utf-8", { fatal = false, ignoreBOM = false } = {}) {
		this.#encoding = LABELS[String(label).trim().toLowerCase()];

		if (!this.#encoding) {
			throw new RangeError(`The encoding "${label}" is not supported`);
		}

		this.#fatal = Boolean(fatal);
		this.#ignoreBom = Boolean(ignoreBOM);
	}

	get encoding() {
		return this.#encoding;
	}

	get fatal() {
		return this.#fatal;
	}

	get ignoreBOM() {
		return this.#ignoreBom;
	}

	/** `stream` なら、途中で切れた文字を次の呼び出しまで残す。 */
	decode(input, { stream = false } = {}) {
		let bytes = view(input);

		if (this.#rest.length) {
			const joined = new Uint8Array(this.#rest.length + bytes.length);

			joined.set(this.#rest);
			joined.set(bytes, this.#rest.length);
			bytes = joined;
			this.#rest = [];
		}

		let text;

		try {
			text = this.#encoding === "utf-8" ? this.#utf8(bytes, stream)
				: this.#encoding === "windows-1252" ? this.#latin(bytes)
				: this.#utf16(bytes, stream);
		} catch (error) {
			this.#rest = [];
			this.#started = false;
			throw error;
		}

		if (!this.#started && text && !this.#ignoreBom && text.charCodeAt(0) === 0xfeff) {
			text = text.slice(1);
			this.#started = true;
		}

		this.#started = stream && (this.#started || text.length > 0);
		return text;
	}

	/** 読めないバイトを U+FFFD にするか、例外にする。 */
	#invalid() {
		if (this.#fatal) {
			throw new TypeError("The encoded data was not valid");
		}

		return 0xfffd;
	}

	/** 標準と同じ区切りで、不正な並びを一つずつ置き換える。 */
	#utf8(bytes, stream) {
		const units = [];
		let at = 0;

		while (at < bytes.length) {
			const first = bytes[at];

			if (first < 0x80) {
				units.push(first);
				at++;
				continue;
			}

			const size = first >= 0xc2 && first <= 0xdf ? 2 : first >= 0xe0 && first <= 0xef ? 3
				: first >= 0xf0 && first <= 0xf4 ? 4 : 0;

			if (!size) {
				units.push(this.#invalid());
				at++;
				continue;
			}

			// 二つ目のバイトだけは、長すぎる表現とサロゲートを除くため範囲が狭い。
			let low = first === 0xe0 ? 0xa0 : first === 0xf0 ? 0x90 : 0x80;
			let high = first === 0xed ? 0x9f : first === 0xf4 ? 0x8f : 0xbf;
			let code = first & (0x7f >> size);
			let count = 1;

			while (count < size && bytes[at + count] >= low && bytes[at + count] <= high) {
				code = (code << 6) | (bytes[at + count] & 0x3f);
				low = 0x80;
				high = 0xbf;
				count++;
			}

			if (count < size) {
				if (stream && at + count === bytes.length) {
					this.#rest = [...bytes.subarray(at)];
					break;
				}

				units.push(this.#invalid());
			} else if (code > 0xffff) {
				units.push(0xd800 + ((code - 0x10000) >> 10), 0xdc00 + ((code - 0x10000) & 0x3ff));
			} else {
				units.push(code);
			}

			at += count;
		}

		return join(units);
	}

	/** 一バイトを一文字にする。 */
	#latin(bytes) {
		return join(Array.from(bytes, (byte) =>
			byte >= 0x80 && byte <= 0x9f ? HIGH.charCodeAt(byte - 0x80) : byte));
	}

	/** 二バイトずつ読み、組にならないサロゲートを置き換える。 */
	#utf16(bytes, stream) {
		const [low, high] = this.#encoding === "utf-16le" ? [0, 1] : [1, 0];
		const units = [];
		const end = bytes.length - (bytes.length % 2);

		for (let at = 0; at < end; at += 2) {
			units.push(bytes[at + low] | (bytes[at + high] << 8));
		}

		let kept = end;

		if (stream && units.length && (units[units.length - 1] & 0xfc00) === 0xd800) {
			units.pop();
			kept -= 2;
		}

		for (let index = 0; index < units.length; index++) {
			const kind = units[index] & 0xfc00;

			if (kind === 0xd800 && (units[index + 1] & 0xfc00) === 0xdc00) {
				index++;
			} else if (kind === 0xd800 || kind === 0xdc00) {
				units[index] = this.#invalid();
			}
		}

		if (stream) {
			this.#rest = [...bytes.subarray(kept)];
		} else if (kept < bytes.length && (units[units.length - 1] !== 0xfffd || (bytes[kept - 2 + high] & 0xfc) !== 0xd8)) {
			// 残った一バイトは、直前の片方だけのサロゲートとまとめて一つに数える。
			units.push(this.#invalid());
		}

		return join(units);
	}
}

/** 一文字を一バイトとみなして Base64 にする。 */
function btoa(input) {
	const text = String(input);
	let result = "";

	for (let at = 0; at < text.length; at += 3) {
		const codes = [0, 1, 2].map((index) => text.charCodeAt(at + index));

		if (codes.some((code) => code > 0xff)) {
			throw failure("The string contains characters outside of the Latin1 range", "InvalidCharacterError");
		}

		const bits = (codes[0] << 16) | (codes[1] << 8) | codes[2];

		result += DIGITS[bits >> 18] + DIGITS[(bits >> 12) & 63]
			+ (at + 1 < text.length ? DIGITS[(bits >> 6) & 63] : "=")
			+ (at + 2 < text.length ? DIGITS[bits & 63] : "=");
	}

	return result;
}

/** Base64 を、一バイトを一文字にした文字列へ戻す。 */
function atob(input) {
	let text = String(input).replace(/[\t\n\f\r ]/g, "");

	if (text.length % 4 === 0) {
		text = text.replace(/==?$/, "");
	}

	if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) {
		throw failure("The string is not correctly encoded", "InvalidCharacterError");
	}

	const codes = [];
	let bits = 0;
	let count = 0;

	for (const digit of text) {
		bits = ((bits << 6) | DIGITS.indexOf(digit)) & 0xffffff;
		count += 6;

		if (count >= 8) {
			count -= 8;
			codes.push((bits >> count) & 0xff);
		}
	}

	return join(codes);
}

install({ TextEncoder, TextDecoder, atob, btoa });
