/**
 * WebAssembly の線形メモリと JS の値を変換する。
 *
 * メモリが広がると以前のビューは使えなくなるため、毎回作り直す。読み取った配列は、
 * Engine に処理が戻る前に使い終えること。
 */

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/**
 * @typedef {object} MemoryExports
 * @property {WebAssembly.Memory} memory 線形メモリ
 * @property {(length: number) => number} ruvo_alloc 領域の確保。渡した先の関数が解放する
 */

/** Rust 側とのバイト列のやり取り。 */
export class WasmMemory {
	/**
	 * 対象のモジュールを決める。
	 *
	 * @param {MemoryExports} exports モジュールの公開関数
	 */
	constructor(exports) {
		this.exports = exports;
	}

	/**
	 * 文字列を読む。
	 *
	 * @param {number} pointer 先頭の番地
	 * @param {number} length バイト数
	 * @returns {string} 文字列
	 */
	readString(pointer, length) {
		return decoder.decode(new Uint8Array(this.exports.memory.buffer, pointer, length));
	}

	/**
	 * 呼び出し中だけバイト列を参照する。同じ素材を読むたびに複製しない。
	 *
	 * @param {number} pointer 先頭の番地
	 * @param {number} length バイト数
	 * @returns {Uint8Array<ArrayBuffer>} メモリを直接指すビュー
	 */
	readBytes(pointer, length) {
		return new Uint8Array(this.exports.memory.buffer, pointer, length);
	}

	/**
	 * バイト列を写し取る。呼び出しが終わった後も使える。
	 *
	 * @param {number} pointer 先頭の番地
	 * @param {number} length バイト数
	 * @returns {Uint8Array<ArrayBuffer>} 複製
	 */
	copyBytes(pointer, length) {
		return this.readBytes(pointer, length).slice();
	}

	/**
	 * 64 ビット浮動小数点数の並びを写し取る。
	 *
	 * @param {number} pointer 先頭の番地。8 の倍数
	 * @param {number} count 要素数
	 * @returns {Float64Array} 写し
	 */
	copyDoubles(pointer, count) {
		return new Float64Array(this.exports.memory.buffer, pointer, count).slice();
	}

	/**
	 * 32 ビット浮動小数点数の並びを読む。
	 *
	 * @param {number} pointer 先頭の番地
	 * @param {number} count 要素数
	 * @returns {Float32Array} メモリを直接指すビュー
	 */
	readFloats(pointer, count) {
		return new Float32Array(this.exports.memory.buffer, pointer, count);
	}

	/**
	 * 符号なし 32 ビット整数の並びを読む。
	 *
	 * @param {number} pointer 先頭の番地
	 * @param {number} count 要素数
	 * @returns {Uint32Array} メモリを直接指すビュー
	 */
	readInts(pointer, count) {
		return new Uint32Array(this.exports.memory.buffer, pointer, count);
	}

	/**
	 * 文字列を書く。所有権は、番地を受け取った Rust 側の関数に移る。
	 *
	 * @param {string} text 文字列
	 * @returns {[number, number]} 先頭の番地とバイト数
	 */
	writeString(text) {
		const bytes = encoder.encode(text);
		const pointer = this.exports.ruvo_alloc(bytes.length);

		new Uint8Array(this.exports.memory.buffer, pointer, bytes.length).set(bytes);
		return [pointer, bytes.length];
	}
}
