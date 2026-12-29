// 乱数と要約。crypto.getRandomValues、randomUUID と、subtle のうち要約と鍵付き要約を用意する。
import { digest, hmac, pbkdf2 } from "ruvo-node:hashes";
import { failure, install } from "ruvo-web:install";

/** 一度に求められる量の上限。ブラウザと同じ値。 */
const LIMIT = 65536;
const LENGTHS = { "SHA-1": 20, "SHA-256": 32, "SHA-384": 48, "SHA-512": 64 };

/** 名前か `{ name }` を、対応する要約の名前にする。 */
function hashName(algorithm) {
	const name = String(algorithm?.name ?? algorithm).toUpperCase();

	if (!(name in LENGTHS)) {
		throw unsupported(name);
	}

	return name;
}

/** 未対応の方式を知らせる例外。 */
function unsupported(name) {
	return failure(`crypto.subtle does not support ${name} in Ruvo`, "NotSupportedError");
}

/** 呼び出しの後で書き換えられても影響しない写しを作る。 */
function copy(data) {
	return ArrayBuffer.isView(data)
		? new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice()
		: new Uint8Array(data).slice();
}

/** JSON の鍵が使う、記号を替えた Base64 を読む。 */
function fromBase64(text) {
	const digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
	const bytes = [];
	let bits = 0;
	let count = 0;

	for (const digit of text) {
		bits = ((bits << 6) | digits.indexOf(digit)) & 0xffffff;
		count += 6;

		if (count >= 8) {
			count -= 8;
			bytes.push((bits >> count) & 0xff);
		}
	}

	return Uint8Array.from(bytes);
}

/** 鍵の中身。CryptoKey のプロパティには出さない。 */
const secrets = new WeakMap();

class CryptoKey {
	constructor(algorithm, extractable, usages) {
		this.type = "secret";
		this.algorithm = algorithm;
		this.extractable = extractable;
		this.usages = usages;
	}
}

/** 鍵を作り、中身を別に覚える。 */
function makeKey(bytes, algorithm, extractable, usages) {
	const key = new CryptoKey(algorithm, Boolean(extractable), [...usages]);

	secrets.set(key, bytes);
	return key;
}

/** 鍵の用途と方式を確かめて中身を返す。 */
function secretOf(key, usage, name) {
	if (!secrets.has(key) || !key.usages.includes(usage) || key.algorithm.name !== name) {
		throw failure("The key cannot be used for this operation", "InvalidAccessError");
	}

	return secrets.get(key);
}

/** 長さによって時間が変わらない比較。 */
function same(a, b) {
	let difference = a.length ^ b.length;

	for (let index = 0; index < a.length; index++) {
		difference |= a[index] ^ (b[index] ?? 0);
	}

	return difference === 0;
}

/** HMAC で署名する。 */
function sign(algorithm, key, data, usage) {
	const name = String(algorithm?.name ?? algorithm).toUpperCase();

	if (name !== "HMAC") {
		throw unsupported(name);
	}

	return hmac(key.algorithm.hash.name, secretOf(key, usage, "HMAC"), copy(data));
}

/** PBKDF2 か HKDF で鍵の元になるバイト列を作る。 */
function derive(algorithm, key, length, usage) {
	const name = String(algorithm.name).toUpperCase();
	const size = length / 8;

	if (name !== "PBKDF2" && name !== "HKDF") {
		throw unsupported(name);
	}

	const hash = hashName(algorithm.hash);
	const secret = secretOf(key, usage, name);

	if (!Number.isInteger(size)) {
		throw failure("The length must be a multiple of 8", "OperationError");
	}

	if (name === "PBKDF2") {
		return pbkdf2(hash, secret, copy(algorithm.salt), algorithm.iterations, size);
	}

	if (size > 255 * LENGTHS[hash]) {
		throw failure("The length is too large", "OperationError");
	}

	const info = copy(algorithm.info);
	const extracted = hmac(hash, copy(algorithm.salt), secret);
	const result = new Uint8Array(size);
	let block = new Uint8Array(0);

	for (let at = 0, index = 1; at < size; at += block.length, index++) {
		block = hmac(hash, extracted, new Uint8Array([...block, ...info, index]));
		result.set(block.subarray(0, size - at), at);
	}

	return result;
}

/** ここにない方式は、理由の分かる失敗にする。 */
const reject = (name) => async (algorithm) => {
	throw unsupported(`${name} with ${algorithm?.name ?? algorithm}`);
};

const subtle = {
	async digest(algorithm, data) {
		return digest(hashName(algorithm), copy(data)).buffer;
	},
	async importKey(format, data, algorithm, extractable, usages) {
		const name = String(algorithm?.name ?? algorithm).toUpperCase();
		let bytes;

		if (!["HMAC", "PBKDF2", "HKDF"].includes(name)) {
			throw unsupported(name);
		}

		if (format === "raw") {
			bytes = copy(data);
		} else if (format === "jwk" && data.kty === "oct") {
			bytes = fromBase64(data.k);
		} else {
			throw unsupported(`the ${format} key format`);
		}

		return makeKey(
			bytes,
			name === "HMAC"
				? { name, hash: { name: hashName(algorithm.hash) }, length: bytes.length * 8 }
				: { name },
			extractable,
			usages,
		);
	},
	async exportKey(format, key) {
		if (format !== "raw") {
			throw unsupported(`the ${format} key format`);
		}

		if (!key.extractable) {
			throw failure("The key is not extractable", "InvalidAccessError");
		}

		return secrets.get(key).slice().buffer;
	},
	async generateKey(algorithm, extractable, usages) {
		if (String(algorithm?.name).toUpperCase() !== "HMAC") {
			throw unsupported(algorithm?.name ?? algorithm);
		}

		const hash = hashName(algorithm.hash);
		const size = algorithm.length ? Math.ceil(algorithm.length / 8) : LENGTHS[hash] > 32 ? 128 : 64;
		const bytes = getRandomValues(new Uint8Array(size));

		return makeKey(bytes, { name: "HMAC", hash: { name: hash }, length: size * 8 }, extractable, usages);
	},
	async sign(algorithm, key, data) {
		return sign(algorithm, key, data, "sign").buffer;
	},
	async verify(algorithm, key, signature, data) {
		return same(sign(algorithm, key, data, "verify"), copy(signature));
	},
	async deriveBits(algorithm, key, length) {
		return derive(algorithm, key, length, "deriveBits").buffer;
	},
	async deriveKey(algorithm, key, target, extractable, usages) {
		const hash = String(target.name).toUpperCase() === "HMAC" ? hashName(target.hash) : null;

		if (!hash) {
			throw unsupported(target.name);
		}

		const length = target.length ?? (LENGTHS[hash] > 32 ? 1024 : 512);
		const bytes = derive(algorithm, key, length, "deriveKey");

		return subtle.importKey("raw", bytes, target, extractable, usages);
	},
	encrypt: reject("encrypt"),
	decrypt: reject("decrypt"),
	wrapKey: reject("wrapKey"),
	unwrapKey: reject("unwrapKey"),
};

/** 整数の配列を、OS の乱数から作った値で埋める。 */
function getRandomValues(array) {
	if (!ArrayBuffer.isView(array) || array instanceof DataView || array instanceof Float32Array
		|| array instanceof Float64Array) {
		throw failure("An integer typed array is required", "TypeMismatchError");
	}

	if (array.byteLength > LIMIT) {
		throw failure(`At most ${LIMIT} bytes can be requested`, "QuotaExceededError");
	}

	new Uint8Array(array.buffer, array.byteOffset, array.byteLength)
		.set(globalThis.__ruvo.random(array.byteLength));
	return array;
}

/** 版 4 の UUID を作る。 */
function randomUUID() {
	const bytes = getRandomValues(new Uint8Array(16));

	bytes[6] = (bytes[6] & 0x0f) | 0x40;
	bytes[8] = (bytes[8] & 0x3f) | 0x80;
	return Array.from(bytes, (byte, index) =>
		([4, 6, 8, 10].includes(index) ? "-" : "") + byte.toString(16).padStart(2, "0")).join("");
}

install({ CryptoKey, crypto: { getRandomValues, randomUUID, subtle } });
