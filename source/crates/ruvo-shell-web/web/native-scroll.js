/**
 * 画面の主なスクロールを、ブラウザ標準のスクロールにする。
 *
 * 中身は上下に余分を付けて Canvas に描かれ、ブラウザがその Canvas ごと動かす。
 */

/**
 * 物理画素に丸めた位置が違うか。Wasm の f32 との往復だけで違いが出たときは動かさない。
 * @param {number} first CSS ピクセルでの位置
 * @param {number} second 比較する位置
 * @param {number} scale 描画倍率
 */
function moved(first, second, scale) {
	return Math.fround(first) !== Math.fround(second)
		&& Math.round(first * scale) !== Math.round(second * scale);
}

/**
 * @typedef {object} Page 単位は CSS ピクセル
 * @property {number} x 枠の横位置
 * @property {number} y 枠の縦位置
 * @property {number} width 枠の幅
 * @property {number} view 枠の高さ
 * @property {number} height 中身全体の高さ
 * @property {number} top Engine のスクロール位置
 * @property {number} margin 上下の余分
 */

/** ブラウザのスクロールの枠。 */
export class NativeScroll {
	/**
	 * 隠した枠を、描画面のすぐ手前に置く。
	 *
	 * @param {HTMLCanvasElement} surface 画面全体の描画面
	 */
	constructor(surface) {
		this.root = document.createElement("div");
		this.root.id = "ruvo-scroll";
		this.root.hidden = true;
		this.spacer = document.createElement("div");
		this.canvas = document.createElement("canvas");
		this.spacer.append(this.canvas);
		this.root.append(this.spacer);
		surface.after?.(this.root);
		/** Engine が知っている位置。 */
		this.top = 0;
		/** ブラウザが実際に置いた位置。端数は倍率に応じて丸められることがある。 */
		this.anchor = 0;
		this.scale = 1;
	}

	/**
	 * ブラウザのスクロールを Engine に伝える。
	 *
	 * @param {(top: number) => void} onScroll 通知先
	 * @param {AbortSignal} signal ホスト停止時に監視を終える
	 */
	watch(onScroll, signal) {
		this.root.addEventListener("scroll", () => {
			if (this.root.hidden) {
				return;
			}

			const top = this.root.scrollTop;

			this.anchor = top;

			if (moved(top, this.top, this.scale)) {
				this.top = top;
				onScroll(top);
			}
		}, { passive: true, signal });
	}

	/**
	 * 枠と中身の位置を合わせる。
	 *
	 * @param {Page} page Engine の値
	 */
	layout({ x, y, width, view, height, top, margin }) {
		const wasHidden = this.root.hidden;
		const scale = globalThis.window?.devicePixelRatio || 1;
		const { style } = this.root;

		style.left = `${x}px`;
		style.top = `${y}px`;
		style.width = `${width}px`;
		style.height = `${view}px`;
		this.spacer.style.height = `${height}px`;
		this.canvas.style.width = `${width}px`;
		this.canvas.style.height = `${view + margin * 2}px`;
		this.root.hidden = false;

		// 毎回書くと慣性が止まる。倍率が変わったときは、同じ位置でも丸め直す。
		if (wasHidden || scale !== this.scale || moved(top, this.top, scale)) {
			this.scale = scale;
			this.top = top;
			this.root.scrollTop = top;
			this.anchor = this.root.scrollTop;
		}

		// 描いた余白を相殺する原点を、ブラウザが実際に置いた位置に合わせる。
		this.canvas.style.top = `${this.anchor - margin}px`;
	}

	/** 画面全体の描画面に戻す。 */
	hide() {
		this.root.hidden = true;
		// hidden だけでは描画面の画素を保持する。次の layout の直後に寸法を設定し直す。
		this.canvas.width = 1;
		this.canvas.height = 1;
	}

	/** 枠を外す。 */
	dispose() {
		this.hide();
		this.root.remove?.();
	}
}
