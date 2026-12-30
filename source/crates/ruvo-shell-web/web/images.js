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

/** 一度だけ展開する画像。読み込み中も完了後も、利用者ごとに結果を通知する。 */
class Resource {
	/**
	 * 同梱素材は世代ごとの番号で、借りたデータは内容で照合する。
	 * Wasm の配列は、この呼び出し中に Blob または照合用の写しに変換する。
	 *
	 * @param {string | Uint8Array<ArrayBuffer>} source URL または画像の中身
	 * @param {string} failure 失敗時のメッセージ
	 * @param {number | null} asset 同梱素材の世代。なければ null
	 */
	constructor(source, failure, asset) {
		this.image = new Image();
		this.users = 0;
		this.asset = asset;
		this.bytes = asset === null && typeof source !== "string" ? source.slice() : null;
		this.blob = "";
		/** @type {(() => void) | null} */
		this.cancel = null;
		/** @type {Promise<string>} 成功すれば空文字列、失敗すれば理由。 */
		this.result = new Promise((resolve) => {
			this.cancel = () => resolve(failure);

			try {
				// 画面の URL を画像の配信元に知らせない。
				// OpenStreetMap はウェブの利用に送り元を求めるので、地図のタイルには origin だけを送る。
				const isMapTile = typeof source === "string"
					&& source.startsWith("https://tile.openstreetmap.org/");

				this.image.referrerPolicy = isMapTile ? "strict-origin-when-cross-origin" : "no-referrer";

				if (typeof source !== "string") {
					this.blob = URL.createObjectURL(new Blob([source], { type: imageType(source) }));
				}

				this.image.src = typeof source === "string" ? source : this.blob;
				this.image.decode().then(() => resolve(""), () => resolve(failure));
			} catch {
				resolve(failure);
			}
		}).finally(() => {
			this.cancel = null;
			this.revoke();
		});
	}

	/** 解放と完了が重なっても、自分で発行した URL だけを一度取り消す。 */
	revoke() {
		if (this.blob) {
			URL.revokeObjectURL(this.blob);
			this.blob = "";
		}
	}

	/** 最後の利用者が離れたら、デコードの完了を待たずに読み込みを止める。 */
	dispose() {
		this.revoke();

		if (this.cancel) {
			this.cancel();
			this.image.removeAttribute?.("src");
		}
	}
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
		/** @type {Map<number, Resource>} */
		this.loaded = new Map();
		/** @type {Map<number, { resource: Resource }>} 同じ番号への再依頼も区別する。 */
		this.pending = new Map();
		/** @type {Map<number, Resource>} 同梱素材は解放まで変わらない番地が世代を表す。 */
		this.assets = new Map();
		/** @type {Set<Resource>} 素材の番号を持たないデータ。 */
		this.data = new Set();
	}

	/**
	 * 読み込みを始める。外から渡された URL は所有しない。
	 *
	 * @param {number} id 番号
	 * @param {string} source 画像の場所
	 */
	load(id, source) {
		const message = source.startsWith("blob:") ? (navigator.language.startsWith("ja") ? "一時画像を読み込めません" : "Cannot load the temporary image")
			: (navigator.language.startsWith("ja") ? `画像を読み込めません: ${source}` : `Cannot load the image: ${source}`);

		this.release(id);
		return this.subscribe(id, new Resource(source, message, null));
	}

	/**
	 * ファイルの中身から読み込む。常に原寸で展開し、表示サイズは描画時に決める。
	 *
	 * @param {number} id 番号
	 * @param {Uint8Array<ArrayBuffer>} bytes ファイルの中身
	 * @param {number | null} [asset] 同梱素材の世代
	 */
	loadData(id, bytes, asset = null) {
		this.release(id);
		let resource = asset === null ? undefined : this.assets.get(asset);

		if (asset === null) {
			for (const entry of this.data) {
				if (entry.bytes?.length === bytes.length && entry.bytes.every((b, i) => b === bytes[i])) {
					resource = entry;
					break;
				}
			}
		}

		if (!resource) {
			const message = navigator.language.startsWith("ja") ? "このブラウザでは読めない形式か、壊れたファイルです" : "The browser cannot read this format, or the file is broken";

			resource = new Resource(bytes, message, asset);

			if (asset === null) {
				this.data.add(resource);
			} else {
				this.assets.set(asset, resource);
			}
		}

		return this.subscribe(id, resource);
	}

	/**
	 * すでに展開済みでも Engine の呼び出しから戻った後に通知する。
	 *
	 * @param {number} id 番号
	 * @param {Resource} resource 展開を共有する画像
	 */
	async subscribe(id, resource) {
		const request = { resource };

		resource.users++;
		this.pending.set(id, request);
		const error = await resource.result;

		if (this.pending.get(id) !== request) {
			return;
		}

		this.pending.delete(id);

		if (error) {
			this.drop(resource);
		} else {
			this.loaded.set(id, resource);
		}

		const { image } = resource;

		this.onLoad(id, image.naturalWidth, image.naturalHeight, error);
	}

	/**
	 * 読み込み済みの画像を返す。
	 *
	 * @param {number} id 番号
	 * @returns {HTMLImageElement | undefined} なければ undefined
	 */
	get(id) {
		return this.loaded.get(id)?.image;
	}

	/**
	 * 画像を手放す。読み込み中なら結果を捨てる。
	 *
	 * @param {number} id 番号
	 */
	release(id) {
		const resource = this.pending.get(id)?.resource ?? this.loaded.get(id);

		if (resource) {
			this.pending.delete(id);
			this.loaded.delete(id);
			this.drop(resource);
		}
	}

	/**
	 * 最後の利用者を外したときだけ、共有している画像も手放す。
	 *
	 * @param {Resource} resource 手放す画像
	 */
	drop(resource) {
		resource.users--;

		if (resource.users === 0) {
			if (resource.asset === null) {
				this.data.delete(resource);
			} else {
				this.assets.delete(resource.asset);
			}

			resource.dispose();
		}
	}

	/** ホストの停止時は結果を通知せず、すべての読み込みを中止する。 */
	dispose() {
		for (const id of this.pending.keys()) {
			this.release(id);
		}

		for (const id of this.loaded.keys()) {
			this.release(id);
		}
	}
}
