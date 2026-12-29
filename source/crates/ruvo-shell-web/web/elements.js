/**
 * アプリのカスタム要素を、描画面の上の要素の位置に重ねる。行の形は src/wasm/elements.rs と
 * 一致させること。
 */

/** @typedef {{ box: HTMLDivElement, element: any, data: string, instance: number }} Shown */

/** モジュール名の前置き。SDK の `webElement` と一致させること。 */
const PREFIX = "web:";

/**
 * 絶対位置と大きさを CSS に書く。
 *
 * @param {CSSStyleDeclaration} style 書き込み先
 * @param {number[]} rect x、y、幅、高さ
 */
function place(style, [x, y, width, height]) {
	style.position = "absolute";
	style.left = `${x}px`;
	style.top = `${y}px`;
	style.width = `${width}px`;
	style.height = `${height}px`;
}

/** 重ねているカスタム要素を持つ。 */
export class Elements {
	/** 層は、最初の要素を重ねるときに作る。 */
	constructor() {
		/** @type {HTMLDivElement | null} */
		this.layer = null;
		/** @type {Map<string, Shown>} */
		this.shown = new Map();
	}

	/**
	 * 一覧に合わせて要素を作り、動かし、外す。
	 *
	 * @param {string} text 一件が一行の一覧
	 */
	update(text) {
		/** @type {Map<string, Shown>} */
		const next = new Map();

		for (const line of text.split("\n")) {
			const [key, module, visible, frame, clip, data] = line.split("\t");

			if (!module?.startsWith(PREFIX)) {
				continue;
			}

			const shown = this.shown.get(key) ?? this.create(module.slice(PREFIX.length), data);
			const outer = clip.split(" ").map(Number);
			const [x, y, width, height] = frame.split(" ").map(Number);

			this.shown.delete(key);
			next.set(key, shown);
			place(shown.box.style, outer);
			shown.box.hidden = visible === "0";
			place(shown.element.style, [x - outer[0], y - outer[1], width, height]);

			// 値は属性ではなく、要素のプロパティに渡す。
			if (shown.data !== data) {
				shown.data = data;
				Object.assign(shown.element, JSON.parse(data).props);
			}
		}

		for (const shown of this.shown.values()) {
			shown.box.remove();
		}

		this.shown = next;
	}

	/**
	 * 要素を一つ作り、イベントを SDK に送る。
	 *
	 * @param {string} tag カスタム要素の名前
	 * @param {string} data 最初の値の JSON
	 * @returns {Shown} 作った要素
	 */
	create(tag, data) {
		if (!this.layer) {
			this.layer = document.createElement("div");
			this.layer.id = "ruvo-elements";
			this.layer.style.cssText = "position: fixed; inset: 0; pointer-events: none;";
			document.getElementById("ruvo-surface")?.after(this.layer);
		}

		const { instance, events } = JSON.parse(data);
		const box = document.createElement("div");
		const element = document.createElement(tag);

		box.style.overflow = "hidden";
		element.style.display = "block";
		element.style.pointerEvents = "auto";

		for (const name of events) {
			element.addEventListener(name, (/** @type {any} */ event) => {
				/** @type {any} */ (globalThis).__ruvoElements?.get(instance)?.(name, event.detail ?? null);
			});
		}

		box.append(element);
		this.layer.append(box);
		return { box, element, data: "", instance };
	}
}
