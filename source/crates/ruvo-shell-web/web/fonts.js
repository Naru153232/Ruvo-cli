/**
 * フォントの指定を番号で管理し、文字の幅と高さを計測する。
 *
 * 主な機能
 * - CSS の font 文字列と番号の対応
 * - アプリのフォントの登録と差し替え
 * - 文字列の幅の計測
 * - 行の高さの元になる ascent と descent の計測
 */

/** フォントの一覧と、計測用の描画対象。 */
export class Fonts {
	/**
	 * 計測用の描画対象を作る。画面には出さない。
	 *
	 * @param {() => void} onLoad 登録したフォントの準備が、後から終わったときの通知先
	 */
	constructor(onLoad) {
		this.onLoad = onLoad;
		/** @type {Map<number, Map<string, FontFace>>} 素材ごとに所有する書体。 */
		this.faces = new Map();
		const context = document.createElement("canvas").getContext("2d");

		if (!context) {
			throw new Error((navigator.language.startsWith("ja") ? "このブラウザでは Canvas 2D を使えません" : "Canvas 2D is not available in this browser"));
		}

		this.context = context;
		/** @type {string[]} */
		this.list = [];
	}

	/**
	 * フォントの指定を登録する。同じ指定を二度登録しないのは Rust 側の役割。
	 *
	 * @param {string} font CSS の font
	 * @returns {number} 番号
	 */
	register(font) {
		return this.list.push(font) - 1;
	}

	/**
	 * フォントファイルを使えるようにする。同じ素材内で名前、太さ、傾きが同じなら置き換える。
	 *
	 * @param {string} family 書体の名前
	 * @param {string} weight 太さ、またはその範囲
	 * @param {boolean} isItalic 斜体か
	 * @param {Uint8Array<ArrayBuffer> | string} bytes ファイルの中身か、`local()` の指定
	 * @param {number} owner 素材の登録番号。0 はホストが用意した書体
	 * @param {string} [unicodeRange] 使う文字の範囲。空ならすべて
	 * @returns {boolean} 読めないことがすぐに分かったら false
	 */
	add(family, weight, isItalic, bytes, owner = 0, unicodeRange = "") {
		const style = isItalic ? "italic" : "normal";
		// 名前は CSS の文字列ではなく、そのままの文字として扱われる。引用符を付けてはいけない。
		let face;

		try {
			face = new FontFace(family, bytes, unicodeRange ? { weight, style, unicodeRange } : { weight, style });
		} catch {
			// 読めない素材の差し替えが、画面全体の停止にならないようにする。
			return false;
		}

		if (face.status === "error") {
			face.loaded.catch((error) => {
				console.error((navigator.language.startsWith("ja") ? `フォントを読み込めません: ${family}: ${error}` : `Cannot load the font: ${family}: ${error}`));
			});
			return false;
		}

		const key = JSON.stringify([family, weight, style, unicodeRange]);
		const faces = this.faces.get(owner) ?? new Map();
		const old = faces.get(key);

		if (old) {
			document.fonts.delete(old);
		}

		document.fonts.add(face);
		faces.set(key, face);
		this.faces.set(owner, faces);

		// すぐに使えるかはブラウザによる。後から準備が終わったら測り直す。
		if (face.status !== "loaded") {
			face.load().then(() => {
				if (this.faces.get(owner)?.get(key) === face) {
					this.onLoad();
				}
			}, (error) => {
				if (this.faces.get(owner)?.get(key) !== face) {
					return;
				}

				console.error((navigator.language.startsWith("ja") ? `フォントを読み込めません: ${family}: ${error}` : `Cannot load the font: ${family}: ${error}`));
			});
		}

		return true;
	}

	/**
	 * 素材を削除する。ページやほかの素材が用意した同名の書体には触れない。
	 *
	 * @param {number} owner 素材の登録番号
	 */
	release(owner) {
		const faces = this.faces.get(owner);

		if (!faces) {
			return;
		}

		for (const face of faces.values()) {
			document.fonts.delete(face);
		}

		this.faces.delete(owner);
	}

	/** ホストの書体と番号をすべて手放す。遅れて届く読み込み結果も無効になる。 */
	dispose() {
		for (const owner of this.faces.keys()) {
			this.release(owner);
		}

		this.list.length = 0;
	}

	/**
	 * 文字列の幅を測る。
	 *
	 * @param {number} id フォントの番号
	 * @param {string} text 文字列
	 * @param {number} letterSpacing 字間
	 * @returns {number} 幅
	 */
	width(id, text, letterSpacing) {
		this.context.font = this.list[id];
		this.context.letterSpacing = `${letterSpacing}px`;
		return this.context.measureText(text).width;
	}

	/**
	 * フォントの基線より上の高さを返す。
	 *
	 * @param {number} id フォントの番号
	 * @returns {number} 高さ
	 */
	ascent(id) {
		this.context.font = this.list[id];
		return this.context.measureText("x").fontBoundingBoxAscent;
	}

	/**
	 * フォントの基線より下の深さを返す。
	 *
	 * @param {number} id フォントの番号
	 * @returns {number} 深さ
	 */
	descent(id) {
		this.context.font = this.list[id];
		return this.context.measureText("x").fontBoundingBoxDescent;
	}
}
