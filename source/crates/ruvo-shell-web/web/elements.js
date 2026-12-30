/**
 * アプリのカスタム要素を、描画面の上の要素の位置に重ねる。行の形は src/wasm/elements.rs と
 * 一致させること。
 */

/**
 * @typedef {object} Shown 表示中の要素と、指定を消すときに戻す既定値
 * @property {HTMLDivElement} box 表示範囲
 * @property {any} element カスタム要素
 * @property {string} data 直前の指定
 * @property {Map<string, { own: boolean, value: unknown }>} defaults 指定前の値と所有場所
 */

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

/**
 * 指定から外れたプロパティを先に戻し、今回の指定を適用する。
 *
 * @param {Shown} shown 更新する要素
 * @param {Record<string, unknown>} props 今回の指定
 */
function applyProps({ element, defaults }, props) {
	for (const [name, original] of defaults) {
		if (Object.hasOwn(props, name)) {
			continue;
		}

		if (!original.own && Object.hasOwn(element, name)) {
			// 後付けの値を外すと、継承していたプロパティも元通り見える。
			delete element[name];
		} else {
			// 継承した setter で管理する値は、同じ setter を通して戻す。
			element[name] = original.value;
		}

		defaults.delete(name);
	}

	// ほかのプロパティの setter が既定値を変える前にまとめて覚える。
	for (const name of Object.keys(props)) {
		if (!defaults.has(name)) {
			defaults.set(name, { own: Object.hasOwn(element, name), value: element[name] });
		}
	}

	Object.assign(element, props);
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

	/** ホスト終了時に重ねている層を取り除く。 */
	dispose() {
		this.shown.clear();
		this.layer?.remove();
		this.layer = null;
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
				applyProps(shown, JSON.parse(data).props ?? {});
				shown.data = data;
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
		return { box, element, data: "", defaults: new Map() };
	}
}
