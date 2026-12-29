// 要約の計算。MD5、SHA-1、SHA-2 と、それを使う HMAC、PBKDF2 を用意する。

/** 小数部から作る SHA-2 の定数。最初の素数の平方根と立方根の、小数点以下の 64 ビット。 */
function fractions(count, root) {
	const values = [];

	for (let candidate = 2; values.length < count; candidate++) {
		let prime = true;

		for (let divisor = 2; divisor * divisor <= candidate; divisor++) {
			prime &&= candidate % divisor !== 0;
		}

		if (prime) {
			values.push(BigInt.asUintN(64, integerRoot(BigInt(candidate) << BigInt(64 * root), BigInt(root))));
		}
	}

	return values;
}

/** `value` の `degree` 乗根の整数部を、二分して求める。 */
function integerRoot(value, degree) {
	let low = 0n;
	let high = 1n << 70n;

	while (low < high) {
		const middle = (low + high + 1n) >> 1n;

		if (middle ** degree <= value) {
			low = middle;
		} else {
			high = middle - 1n;
		}
	}

	return low;
}

/** 64 ビットの値を、上位と下位の順に並べる。 */
function halves(values) {
	return Int32Array.from(values.flatMap((value) => [Number(value >> 32n), Number(value & 0xffffffffn)]));
}

let tables = null;

/** SHA-2 の定数。初めて使うときに一度だけ作る。 */
function constants() {
	if (!tables) {
		const cubes = fractions(80, 3);
		const squares = fractions(16, 2);
		const upper = (list) => Int32Array.from(list, (value) => Number(value >> 32n));

		tables = {
			k256: upper(cubes.slice(0, 64)),
			k512: halves(cubes),
			h256: upper(squares.slice(0, 8)),
			h512: halves(squares.slice(0, 8)),
			h384: halves(squares.slice(8)),
			// SHA-224 は、SHA-384 の初期値の下位 32 ビットを使う。
			h224: Int32Array.from(squares.slice(8), (value) => Number(value & 0xffffffffn)),
		};
	}

	return tables;
}

/** 終わりの印と長さを足し、`size` の倍数の長さにする。 */
function pad(data, size, little) {
	const field = size / 8;
	const total = Math.ceil((data.length + 1 + field) / size) * size;
	const padded = new Uint8Array(total);
	const view = new DataView(padded.buffer);
	const high = Math.floor(data.length / 0x20000000);

	padded.set(data);
	padded[data.length] = 0x80;
	view.setUint32(total - (little ? 4 : 8), high, little);
	view.setUint32(total - (little ? 8 : 4), (data.length << 3) >>> 0, little);
	return view;
}

/** 32 ビットの値の並びをバイト列にする。 */
function output(words, length, little = false) {
	const bytes = new Uint8Array(words.length * 4);
	const view = new DataView(bytes.buffer);

	words.forEach((word, index) => view.setInt32(index * 4, word, little));
	return bytes.slice(0, length);
}

const left = (value, count) => (value << count) | (value >>> (32 - count));
const right = (value, count) => (value >>> count) | (value << (32 - count));

/** MD5。安全のためには使えず、古い形式の照合にだけ使う。 */
function md5(data) {
	const view = pad(data, 64, true);
	const state = Int32Array.of(0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476);
	const shifts = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
	const table = Int32Array.from({ length: 64 }, (_, i) =>
		Math.floor(Math.abs(Math.sin(i + 1)) * 0x100000000) | 0);

	for (let at = 0; at < view.byteLength; at += 64) {
		let [a, b, c, d] = state;

		for (let i = 0; i < 64; i++) {
			const round = i >> 4;
			const mixed = round === 0 ? (b & c) | (~b & d) : round === 1 ? (d & b) | (~d & c)
				: round === 2 ? b ^ c ^ d : c ^ (b | ~d);
			const index = [i, 5 * i + 1, 3 * i + 5, 7 * i][round] % 16;
			const sum = (a + mixed + table[i] + view.getInt32(at + index * 4, true)) | 0;

			[a, d, c, b] = [d, c, b, (b + left(sum, shifts[round][i % 4])) | 0];
		}

		state[0] += a;
		state[1] += b;
		state[2] += c;
		state[3] += d;
	}

	return output(state, 16, true);
}

/** SHA-1。古い形式との互換のために用意する。 */
function sha1(data) {
	const view = pad(data, 64);
	const state = Int32Array.of(0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0);
	const words = new Int32Array(80);

	for (let at = 0; at < view.byteLength; at += 64) {
		let [a, b, c, d, e] = state;

		for (let i = 0; i < 80; i++) {
			words[i] = i < 16 ? view.getInt32(at + i * 4)
				: left(words[i - 3] ^ words[i - 8] ^ words[i - 14] ^ words[i - 16], 1);
			const mixed = i < 20 ? ((b & c) | (~b & d)) + 0x5a827999
				: i < 40 ? (b ^ c ^ d) + 0x6ed9eba1
				: i < 60 ? ((b & c) | (b & d) | (c & d)) + 0x8f1bbcdc
				: (b ^ c ^ d) + 0xca62c1d6;
			const next = (left(a, 5) + mixed + e + words[i]) | 0;

			e = d;
			d = c;
			c = left(b, 30);
			b = a;
			a = next;
		}

		state[0] += a;
		state[1] += b;
		state[2] += c;
		state[3] += d;
		state[4] += e;
	}

	return output(state, 20);
}

/** SHA-224 と SHA-256 の共通部分。 */
function sha256(data, initial, length) {
	const { k256 } = constants();
	const view = pad(data, 64);
	const state = Int32Array.from(initial);
	const words = new Int32Array(64);

	for (let at = 0; at < view.byteLength; at += 64) {
		let [a, b, c, d, e, f, g, h] = state;

		for (let i = 0; i < 64; i++) {
			if (i < 16) {
				words[i] = view.getInt32(at + i * 4);
			} else {
				const x = words[i - 15];
				const y = words[i - 2];

				words[i] = words[i - 16] + (right(x, 7) ^ right(x, 18) ^ (x >>> 3)) + words[i - 7]
					+ (right(y, 17) ^ right(y, 19) ^ (y >>> 10));
			}

			const first = (h + (right(e, 6) ^ right(e, 11) ^ right(e, 25)) + ((e & f) ^ (~e & g))
				+ k256[i] + words[i]) | 0;
			const second = (right(a, 2) ^ right(a, 13) ^ right(a, 22)) + ((a & b) ^ (a & c) ^ (b & c));

			h = g;
			g = f;
			f = e;
			e = (d + first) | 0;
			d = c;
			c = b;
			b = a;
			a = (first + second) | 0;
		}

		[a, b, c, d, e, f, g, h].forEach((value, index) => { state[index] += value; });
	}

	return output(state, length);
}

/** SHA-384 と SHA-512 の共通部分。64 ビットの値を、上位と下位の 32 ビットに分けて計算する。 */
function sha512(data, initial, length) {
	const { k512 } = constants();
	const view = pad(data, 128);
	const state = Int32Array.from(initial);
	const words = new Int32Array(160);
	/** 作業用の a から h。二つずつで一つの値。 */
	const v = new Int32Array(16);

	for (let at = 0; at < view.byteLength; at += 128) {
		for (let i = 0; i < 32; i++) {
			words[i] = view.getInt32(at + i * 4);
		}

		for (let i = 32; i < 160; i += 2) {
			const xh = words[i - 30];
			const xl = words[i - 29];
			const yh = words[i - 4];
			const yl = words[i - 3];
			const low = (words[i - 31] >>> 0) + (words[i - 13] >>> 0)
				+ ((((xl >>> 1) | (xh << 31)) ^ ((xl >>> 8) | (xh << 24)) ^ ((xl >>> 7) | (xh << 25))) >>> 0)
				+ ((((yl >>> 19) | (yh << 13)) ^ ((yh >>> 29) | (yl << 3)) ^ ((yl >>> 6) | (yh << 26))) >>> 0);

			words[i + 1] = low;
			words[i] = words[i - 32] + words[i - 14] + Math.floor(low / 0x100000000)
				+ (((xh >>> 1) | (xl << 31)) ^ ((xh >>> 8) | (xl << 24)) ^ (xh >>> 7))
				+ (((yh >>> 19) | (yl << 13)) ^ ((yl >>> 29) | (yh << 3)) ^ (yh >>> 6));
		}

		v.set(state);

		for (let i = 0; i < 160; i += 2) {
			const [ah, al, bh, bl, ch, cl, , , eh, el, fh, fl, gh, gl, hh, hl] = v;
			const low = (hl >>> 0) + (k512[i + 1] >>> 0) + (words[i + 1] >>> 0)
				+ ((((el >>> 14) | (eh << 18)) ^ ((el >>> 18) | (eh << 14)) ^ ((eh >>> 9) | (el << 23))) >>> 0)
				+ (((el & fl) ^ (~el & gl)) >>> 0);
			const high = (hh + k512[i] + words[i] + Math.floor(low / 0x100000000)
				+ (((eh >>> 14) | (el << 18)) ^ ((eh >>> 18) | (el << 14)) ^ ((el >>> 9) | (eh << 23)))
				+ ((eh & fh) ^ (~eh & gh))) | 0;
			const sumLow = (low >>> 0)
				+ ((((al >>> 28) | (ah << 4)) ^ ((ah >>> 2) | (al << 30)) ^ ((ah >>> 7) | (al << 25))) >>> 0)
				+ (((al & bl) ^ (al & cl) ^ (bl & cl)) >>> 0);
			const sumHigh = high + Math.floor(sumLow / 0x100000000)
				+ (((ah >>> 28) | (al << 4)) ^ ((al >>> 2) | (ah << 30)) ^ ((al >>> 7) | (ah << 25)))
				+ ((ah & bh) ^ (ah & ch) ^ (bh & ch));
			const nextLow = (v[7] >>> 0) + (low >>> 0);

			v[8] = v[6] + high + Math.floor(nextLow / 0x100000000);
			v[9] = nextLow;
			v.set([eh, el, fh, fl, gh, gl], 10);
			v.set([sumHigh, sumLow, ah, al, bh, bl, ch, cl], 0);
		}

		for (let i = 0; i < 16; i += 2) {
			const low = (state[i + 1] >>> 0) + (v[i + 1] >>> 0);

			state[i + 1] = low;
			state[i] += v[i] + Math.floor(low / 0x100000000);
		}
	}

	return output(state, length);
}

/** 方式ごとの計算と、HMAC で使う区切りの大きさ。 */
const METHODS = {
	MD5: [md5, 64],
	SHA1: [sha1, 64],
	SHA224: [(data) => sha256(data, constants().h224, 28), 64],
	SHA256: [(data) => sha256(data, constants().h256, 32), 64],
	SHA384: [(data) => sha512(data, constants().h384, 48), 128],
	SHA512: [(data) => sha512(data, constants().h512, 64), 128],
};

/** `sha256`、`SHA-256`、`RSA-SHA256` のどの書き方でも方式を探す。 */
function method(name) {
	const found = METHODS[String(name).toUpperCase().replace(/^RSA-/, "").replace("-", "")];

	if (!found) {
		throw new Error(`Digest method not supported: ${name}`);
	}

	return found;
}

/** `data` の要約を返す。 */
export function digest(name, data) {
	return method(name)[0](data);
}

/** 二つのバイト列をつなぐ。 */
function concat(a, b) {
	const joined = new Uint8Array(a.length + b.length);

	joined.set(a);
	joined.set(b, a.length);
	return joined;
}

/** 鍵付きの要約を返す。 */
export function hmac(name, key, data) {
	const [run, size] = method(name);
	const block = new Uint8Array(size);

	block.set(key.length > size ? run(key) : key);
	const inner = run(concat(block.map((byte) => byte ^ 0x36), data));

	return run(concat(block.map((byte) => byte ^ 0x5c), inner));
}

/** パスワードから `length` バイトの鍵を作る。 */
export function pbkdf2(name, password, salt, iterations, length) {
	const result = new Uint8Array(length);
	const count = new DataView(new ArrayBuffer(4));

	for (let at = 0, index = 1; at < length; index++) {
		count.setUint32(0, index);
		let block = hmac(name, password, concat(salt, new Uint8Array(count.buffer)));
		const total = block.slice();

		for (let round = 1; round < iterations; round++) {
			block = hmac(name, password, block);

			for (let i = 0; i < total.length; i++) {
				total[i] ^= block[i];
			}
		}

		result.set(total.subarray(0, length - at), at);
		at += total.length;
	}

	return result;
}

/** 使える方式の名前。 */
export const names = ["md5", "sha1", "sha224", "sha256", "sha384", "sha512"];
