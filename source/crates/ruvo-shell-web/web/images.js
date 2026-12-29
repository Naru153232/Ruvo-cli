/**
 * 画像の読み込みと保持を担当する。
 *
 * 主な機能
 * - 読み込みとデコード、結果の通知
 * - 使わなくなった画像の解放
 */

/** SVG かを見分けるために読む長さ。 */
const SNIFFED_BYTES = 1024;

/**
 * 画像の中身から、ブラウザに伝える種類を決める。
 *
 * ビットマップの形式はブラウザが中身で見分けるが、SVG だけは種類を伝えないと読まない。
 *
 * @param {Uint8Array} bytes ファイルの中身
 * @returns {string} MIME タイプ。ブラウザに任せるなら空文字列
 */
export function imageType(bytes) {
	const head = new TextDecoder().decode(bytes.subarray(0, SNIFFED_BYTES)).trimStart();
	const isMarkup = head.startsWith("<");

	return isMarkup && (head.includes("<svg") || head.startsWith("<?xml")) ? "image/svg+xml" : "";
}

/** Engine が付けた番号で画像を持つ。 */
export class Images {
	/**
	 * 通知先を決める。
	 *
	 * @param {(id: number, width: number, height: number, error: string) => void} onLoad
	 *     読み込みの結果。失敗したら error に理由が入る
	 */
	constructor(onLoad) {
		this.onLoad = onLoad;
		/** @type {Map<number, HTMLImageElement>} */
		this.loaded = new Map();
		/** @type {Set<number>} 読み込み中に解放されたものを捨てるために使う。 */
		this.pending = new Set();
	}

	/**
	 * 読み込みを始める。相対パスはページの場所を基準にする。
	 *
	 * @param {number} id 番号
	 * @param {string} source 画像の場所
	 */
	load(id, source) {
		const message = source.startsWith("blob:") ? (navigator.language.startsWith("ja") ? "一時画像を読み込めません" : "Cannot load the temporary image")
			: (navigator.language.startsWith("ja") ? `画像を読み込めません: ${source}` : `Cannot load the image: ${source}`);

		return this.decode(id, source, message);
	}

	/**
	 * ファイルの中身から読み込む。
	 *
	 * @param {number} id 番号
	 * @param {Uint8Array<ArrayBuffer>} bytes ファイルの中身
	 */
	async loadData(id, bytes) {
		const url = URL.createObjectURL(new Blob([bytes], { type: imageType(bytes) }));

		await this.decode(id, url, (navigator.language.startsWith("ja") ? "このブラウザでは読めない形式か、壊れたファイルです" : "The browser cannot read this format, or the file is broken"));
		URL.revokeObjectURL(url);
	}

	/**
	 * デコードして保持し、結果を通知する。
	 *
	 * @param {number} id 番号
	 * @param {string} url 画像の URL
	 * @param {string} failure 失敗したときに伝える理由
	 */
	async decode(id, url, failure) {
		this.pending.add(id);
		const image = new Image();
		let error = "";

		try {
			// 画面の URL を画像の配信元に知らせない。
			image.referrerPolicy = "no-referrer";
			image.src = url;
			await image.decode();
		} catch {
			error = failure;
		}

		if (!this.pending.delete(id)) {
			return;
		}

		if (!error) {
			this.loaded.set(id, image);
		}

		this.onLoad(id, image.naturalWidth, image.naturalHeight, error);
	}

	/**
	 * 読み込み済みの画像を返す。
	 *
	 * @param {number} id 番号
	 * @returns {HTMLImageElement | undefined} なければ undefined
	 */
	get(id) {
		return this.loaded.get(id);
	}

	/**
	 * 画像を手放す。読み込み中なら結果を捨てる。
	 *
	 * @param {number} id 番号
	 */
	release(id) {
		this.pending.delete(id);
		this.loaded.delete(id);
	}
}
