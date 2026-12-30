/**
 * 画面の主なスクロールを、ブラウザ標準のスクロールにする。
 *
 * 中身は上下に余分を付けて Canvas に描かれ、ブラウザがその Canvas ごと動かす。
 */

/** この差までは、ブラウザと Engine の位置が同じとみなす。 */
const SAME = 0.5;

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
	}

	/**
	 * ブラウザのスクロールを Engine に伝える。
	 *
	 * @param {(top: number) => void} onScroll 通知先
	 * @param {AbortSignal} signal ホスト停止時に監視を終える
	 */
	watch(onScroll, signal) {
		this.root.addEventListener("scroll", () => {
			const top = this.root.scrollTop;

			if (!this.root.hidden && Math.abs(top - this.top) > SAME) {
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
		const { style } = this.root;

		style.left = `${x}px`;
		style.top = `${y}px`;
		style.width = `${width}px`;
		style.height = `${view}px`;
		this.spacer.style.height = `${height}px`;
		this.canvas.style.top = `${top - margin}px`;
		this.canvas.style.width = `${width}px`;
		this.canvas.style.height = `${view + margin * 2}px`;
		this.root.hidden = false;

		// 毎回書くと、指を離した後の慣性が止まる。Engine が位置を変えたときだけ書く。
		if (wasHidden || Math.abs(top - this.top) > SAME) {
			this.top = top;
			this.root.scrollTop = top;
		}
	}

	/** 画面全体の描画面に戻す。 */
	hide() {
		this.root.hidden = true;
	}

	/** 枠を外す。 */
	dispose() {
		this.root.remove?.();
	}
}
