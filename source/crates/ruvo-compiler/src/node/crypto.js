// Node.js の crypto のうち、要約、鍵付き要約、鍵の導出、乱数を用意する。
"use strict";
require("ruvo-web:crypto");
const { Buffer } = require("ruvo-node:buffer");
const { Transform } = require("ruvo-node:stream");
const { digest, hmac, names, pbkdf2 } = require("ruvo-node:hashes");

/** 文字列かバイト列を Buffer にする。 */
function bytes(data, encoding) {
	return typeof data === "string" ? Buffer.from(data, encoding)
		: Buffer.from(data.buffer ?? data, data.byteOffset, data.byteLength);
}

/** 秘密の鍵の入れ物。公開鍵と秘密鍵の組は扱わない。 */
class KeyObject {
	#data;
	type = "secret";

	constructor(data) {
		this.#data = Buffer.from(bytes(data));
	}

	get symmetricKeySize() {
		return this.#data.length;
	}

	export() {
		return Buffer.from(this.#data);
	}

	equals(other) {
		return other instanceof KeyObject && this.#data.equals(other.export());
	}
}

/** 少しずつ受け取り、最後に一度だけ計算する。 */
class Digest extends Transform {
	#parts = [];
	#finish;
	#done = false;

	constructor(finish) {
		super();
		this.#finish = finish;
	}

	update(data, encoding) {
		if (this.#done) {
			throw new Error("Digest already called");
		}

		this.#parts.push(Buffer.from(bytes(data, encoding)));
		return this;
	}

	digest(encoding) {
		if (this.#done) {
			throw new Error("Digest already called");
		}

		this.#done = true;
		const result = Buffer.from(this.#finish(Buffer.concat(this.#parts)));

		return encoding && encoding !== "buffer" ? result.toString(encoding) : result;
	}

	/** 途中までの内容を引き継いだ、別の計算を作る。 */
	copy() {
		const other = new Digest(this.#finish);

		other.#parts = [...this.#parts];
		return other;
	}

	_transform(chunk, encoding, callback) {
		this.update(chunk, encoding);
		callback();
	}

	_flush(callback) {
		callback(null, this.digest());
	}
}

/** 知らない方式は、計算の前に知らせる。 */
function createHash(name) {
	digest(name, new Uint8Array(0));
	return new Digest((data) => digest(name, data));
}

function createHmac(name, key) {
	const secret = key instanceof KeyObject ? key.export() : Buffer.from(bytes(key));

	digest(name, new Uint8Array(0));
	return new Digest((data) => hmac(name, secret, data));
}

/** 上限を超える量は分けて求める。 */
function fill(buffer) {
	const view = new Uint8Array(buffer.buffer ?? buffer, buffer.byteOffset ?? 0, buffer.byteLength);

	for (let at = 0; at < view.length; at += 65536) {
		crypto.getRandomValues(view.subarray(at, at + 65536));
	}

	return buffer;
}

function randomBytes(size, callback) {
	const result = fill(Buffer.alloc(size));

	if (callback) {
		queueMicrotask(() => callback(null, result));
		return undefined;
	}

	return result;
}

/** どの値も同じ確率になるよう、範囲からはみ出した乱数は使わない。 */
function randomInt(first, second, third) {
	const [low, high, callback] = typeof second === "number" ? [first, second, third] : [0, first, second];
	const range = high - low;
	const limit = 2 ** 48 - (2 ** 48 % range);
	let value;

	if (!(range > 0 && range <= 2 ** 48 - 1)) {
		throw new RangeError("The range is invalid");
	}

	do {
		value = randomBytes(6).readUIntBE(0, 6);
	} while (value >= limit);

	value = low + (value % range);

	if (callback) {
		queueMicrotask(() => callback(null, value));
		return undefined;
	}

	return value;
}

/** 内容の違いで時間が変わらない比較。 */
function timingSafeEqual(a, b) {
	const [x, y] = [bytes(a), bytes(b)];
	let difference = 0;

	if (x.length !== y.length) {
		throw new RangeError("Input buffers must have the same byte length");
	}

	for (let index = 0; index < x.length; index++) {
		difference |= x[index] ^ y[index];
	}

	return difference === 0;
}

function pbkdf2Sync(password, salt, iterations, length, name) {
	return Buffer.from(pbkdf2(name, bytes(password), bytes(salt), iterations, length));
}

/** 用意していない方式の呼び出しを、理由の分かる失敗にする。 */
const missing = (name) => () => {
	throw new Error(`crypto.${name} is not supported in Ruvo`);
};

module.exports = {
	createHash,
	createHmac,
	createSecretKey: (key, encoding) => new KeyObject(bytes(key, encoding)),
	KeyObject,
	getHashes: () => [...names],
	getCiphers: () => [],
	getRandomValues: (array) => crypto.getRandomValues(array),
	hash: (name, data, encoding = "hex") => createHash(name).update(data).digest(encoding),
	pbkdf2Sync,
	pbkdf2(password, salt, iterations, length, name, callback) {
		setTimeout(() => {
			let result;

			try {
				result = pbkdf2Sync(password, salt, iterations, length, name);
			} catch (error) {
				callback(error);
				return;
			}

			callback(null, result);
		}, 0);
	},
	randomBytes,
	randomFillSync: fill,
	randomFill(buffer, callback) {
		fill(buffer);
		queueMicrotask(() => callback(null, buffer));
	},
	randomInt,
	randomUUID: () => crypto.randomUUID(),
	pseudoRandomBytes: randomBytes,
	timingSafeEqual,
	webcrypto: crypto,
	subtle: crypto.subtle,
	constants: {},
};

for (const name of [
	"createCipheriv", "createDecipheriv", "createSign", "createVerify", "createDiffieHellman", "createECDH",
	"createPrivateKey", "createPublicKey", "generateKeyPair", "generateKeyPairSync",
	"privateDecrypt", "privateEncrypt", "publicDecrypt", "publicEncrypt", "scrypt", "scryptSync", "sign", "verify",
]) {
	module.exports[name] = missing(name);
}
