/**
 * Canvas に描いた要素のラベル、位置、操作を支援技術へ公開する。
 * 通常のタッチやマウス入力は下の Canvas に届き、ヒット判定は共通 Engine が行う。
 */

import { createEditor } from "./text-input.js";

/**
 * @typedef {object} Item 共通 Engine の読み上げ要素
 * @property {string} id 64 ビットの十進文字列
 * @property {string} role WAI-ARIA の役割。文字だけの要素では "text"
 * @property {boolean} pressable 押すとクリックになるか
 * @property {string} label 表示名
 * @property {string | null} value 非公開の値には null
 * @property {[number, number, number, number]} bounds 左、上、幅、高さ
 * @property {boolean} disabled 操作不可か
 * @property {boolean} focused Engine にフォーカスがあるか
 * @property {boolean} [multiline] 改行を入れられる入力欄か
 * @property {"true" | "false" | "mixed"} [checked] チェックの状態
 * @property {boolean} [selected] 選ばれているか
 * @property {boolean} [expanded] 開いているか
 * @property {number} [level] 見出しと、階層のある一覧の行の段階
 * @property {{ min: number, max: number, now: number | null }} [range] スライダーと進み具合の値
 * @property {string} [description] 名前の後に読み上げる補足
 * @property {"polite" | "assertive"} [live] 変わったときに読み上げる方法
 * @property {boolean} [busy] 内容を更新している途中か
 * @property {string} [identifier] 自動テストが要素を探すときの名前
 * @property {string} [language] 読み上げる言語のタグ
 */

/**
 * @typedef {object} Actions 押下のほかの操作の通知先
 * @property {(low: number, high: number, isIncrease: boolean) => void} [adjust] スライダーの増減
 * @property {() => void} [releaseFocus] フォーカスのある要素がなくなったとき
 */

/** スライダーの今の値が分からないときに使う範囲。増やす操作も減らす操作も受けられる。 */
const UNKNOWN_RANGE = { min: 0, max: 2, now: 1 };

/**
 * 状態を表す aria 属性を求める。
 *
 * @param {Item} item 読み上げ要素
 * @returns {Record<string, string | number | boolean | null | undefined>} 値のない属性は外す
 */
function describeStates(item) {
	const isSelectable = item.role === "tab" || item.role === "treeitem";
	const isToggle = item.role === "button";
	// スライダーは、標準の部品の min、max、value が同じ情報を伝える。
	const range = item.role === "slider" ? undefined : item.range;
	const hasRange = item.role === "slider" || item.range !== undefined;

	return {
		"aria-pressed": isToggle ? item.checked : null,
		"aria-checked": isToggle ? null : item.checked,
		"aria-selected": isSelectable ? item.selected : null,
		// aria-selected を使えない役割では、今の項目として伝える。
		"aria-current": !isSelectable && item.selected ? true : null,
		"aria-expanded": item.expanded,
		"aria-level": item.level,
		"aria-valuemin": range?.min,
		"aria-valuemax": range?.max,
		"aria-valuenow": range?.now,
		"aria-valuetext": hasRange ? item.value : null,
		"aria-description": item.description,
		"aria-live": item.live,
		"aria-busy": item.busy,
		"data-testid": item.identifier,
		lang: item.language,
	};
}

/**
 * 状態の属性をそろえる。同じ値は書き直さず、読み上げの繰り返しを防ぐ。
 *
 * @param {HTMLElement} element 対象の要素
 * @param {Item} item 読み上げ要素
 */
function updateStates(element, item) {
	for (const [name, value] of Object.entries(describeStates(item))) {
		if (value === null || value === undefined || value === "") {
			element.removeAttribute(name);
			continue;
		}

		if (element.getAttribute(name) !== String(value)) {
			element.setAttribute(name, String(value));
		}
	}
}

/**
 * 読み上げ要素に合う DOM の要素を作る。
 *
 * @param {Item} item 読み上げ要素
 * @returns {HTMLElement} 属性を付ける前の要素
 */
function createElement(item) {
	if (item.role === "textbox") {
		return createEditor(item.multiline);
	}

	if (item.role === "slider") {
		const slider = document.createElement("input");

		slider.type = "range";
		slider.step = "any";
		return slider;
	}

	return document.createElement(item.pressable ? "button" : "span");
}

/**
 * 数値への変換で桁を失わずに、WASM 引数の 2 つの整数へ分ける。
 *
 * @param {string} id 要素番号
 * @returns {[number, number]} 下位、上位の順
 */
export function splitId(id) {
	const value = BigInt(id);

	return [Number(value & 0xffffffffn), Number(value >> 32n)];
}

/** 同じ要素の DOM を維持して、画面更新のたびに読み上げ位置が戻るのを防ぐ。 */
export class Accessibility {
	/**
	 * 描画用 Canvas と同じ座標系に、操作を受け付ける要素を並べる。
	 *
	 * @param {(low: number, high: number) => void} activate 押下の通知先
	 * @param {Actions} [actions] ほかの操作の通知先
	 */
	constructor(activate, actions = {}) {
		this.activate = activate;
		this.actions = actions;
		/** @type {HTMLElement | null} Engine に合わせてフォーカスした要素。 */
		this.focused = null;
		this.root = document.createElement("div");
		this.root.id = "ruvo-accessibility";
		document.body.append(this.root);
		/** @type {Map<string, HTMLElement>} */
		this.elements = new Map();
		/** @type {string | null} */
		this.pending = null;
	}

	/**
	 * 入力欄のフォーカス変更が WASM の呼び出しに再入しないよう、処理後にまとめて反映する。
	 *
	 * @param {string} json 公開用の要素一覧
	 */
	update(json) {
		if (this.pending === null) {
			queueMicrotask(() => this.flush());
		}

		this.pending = json;
	}

	/** 予約済みの更新を捨て、読み上げ用の要素を外す。 */
	dispose() {
		this.pending = null;
		this.focused = null;
		this.elements.clear();
		this.root.remove?.();
	}

	/** 通常は描画後に、入力を開始するときは Rust が借用を終えた直後に反映する。 */
	flush() {
		const latest = this.pending;

		this.pending = null;

		if (latest !== null) {
			this.render(JSON.parse(latest));
		}
	}

	/**
	 * 番号を 64 ビットのまま照合し、別の欄へ値や選択を渡さない。
	 * @param {number} low 番号の下位
	 * @param {number} high 番号の上位
	 * @returns {HTMLInputElement | null} 該当する欄が未公開の場合は null
	 */
	editor(low, high) {
		this.flush();
		const id = (BigInt(high >>> 0) << 32n) | BigInt(low >>> 0);
		const element = /** @type {HTMLInputElement | undefined} */ (this.elements.get("textbox-" + id));

		return element && !element.disabled ? element : null;
	}

	/**
	 * ボタンと入力欄はブラウザ標準の要素を使う。フォーカス順は共通 Engine が制御する。
	 *
	 * @param {Item} item 読み上げ要素
	 * @returns {HTMLElement} 作成した要素
	 */
	create(item) {
		const element = createElement(item);

		if (!["button", "textbox", "text"].includes(item.role)) {
			element.setAttribute("role", item.role);
		}

		// 押せない部品も、Engine と同じフォーカスを受け取れるようにする。
		element.tabIndex = -1;

		if (item.pressable || item.role === "textbox") {
			const id = splitId(item.id);
			/** 支援技術が読み上げ用の欄へ直接フォーカスを移した場合も編集を開始する。 */
			const activate = () => {
				if (element.isConnected && element.id !== "ruvo-text-input"
					&& element.getAttribute("aria-disabled") !== "true") {
					this.activate(...id);
				}
			};

			element.addEventListener("click", activate);

			if (item.role === "textbox") {
				element.addEventListener("focus", activate);
			}
		}

		if (item.role === "slider") {
			this.watchSlider(/** @type {HTMLInputElement} */ (element), splitId(item.id));
		}

		return element;
	}

	/**
	 * 支援技術がスライダーの値を変えたら、増減の向きだけを伝える。値はアプリが決める。
	 *
	 * @param {HTMLInputElement} slider スライダー
	 * @param {[number, number]} id 要素番号の下位と上位
	 */
	watchSlider(slider, id) {
		slider.addEventListener("input", () => {
			const before = Number(slider.defaultValue);
			const after = Number(slider.value);

			// アプリが受け付けなかった値を残さない。受け付けた値は次の更新で届く。
			slider.value = slider.defaultValue;

			if (after !== before) {
				this.actions.adjust?.(...id, after > before);
			}
		});
	}

	/**
	 * スライダーの範囲と値をそろえる。
	 *
	 * @param {HTMLInputElement} slider スライダー
	 * @param {Item} item 読み上げ要素
	 */
	updateSlider(slider, item) {
		const { min, max, now } = item.range ?? UNKNOWN_RANGE;
		const value = String(now ?? (min + max) / 2);

		slider.disabled = item.disabled;
		// 範囲の外の値は切り詰められるため、範囲を先に変える。
		slider.min = String(min);
		slider.max = String(max);
		// 増減の向きを判断するときに、変わる前の値として読む。
		slider.defaultValue = value;

		if (slider.value !== value) {
			slider.value = value;
		}
	}

	/**
	 * 入力欄の値と操作の可否をそろえる。編集中の欄の値には触れない。
	 *
	 * @param {HTMLInputElement} element 入力欄
	 * @param {Item} item 読み上げ要素
	 */
	updateField(element, item) {
		const value = item.value ?? "";

		element.disabled = item.disabled;

		if (element.id === "ruvo-text-input") {
			return;
		}

		if (!item.multiline) {
			element.type = item.value === null ? "password" : "text";
		}

		if (element.value !== value) {
			element.value = value;
		}
	}

	/**
	 * 変更された要素の表示名、値、位置、順序を同期する。アプリの文字を HTML として解釈しない。
	 *
	 * @param {Item[]} items 表示順の要素
	 */
	render(items) {
		const next = new Map();
		/** @type {HTMLElement | null} */
		let focused = null;
		let isEditing = false;

		for (const item of items) {
			if (item.role === "img" && !item.label) {
				continue;
			}

			const key = item.role + "-" + item.id;
			const element = this.elements.get(key) ?? this.create(item);

			next.set(key, element);
			const [x, y, width, height] = item.bounds;

			element.style.left = x + "px";
			element.style.top = y + "px";
			element.style.width = Math.max(0, width) + "px";
			element.style.height = Math.max(0, height) + "px";

			// 変化を読み上げる指定は、文字を変える前に付ける。
			updateStates(element, item);

			if (item.role !== "slider"
				&& (item.pressable || item.role === "text" || item.role === "heading" || item.role === "listitem")) {
				if (element.textContent !== item.label) {
					element.textContent = item.label;
				}
			} else {
				element.setAttribute("aria-label", item.label);

				// 編集中の値と選択、IME の変換範囲は TextInput が管理する。
				if (item.role === "textbox") {
					this.updateField(/** @type {HTMLInputElement} */ (element), item);
				}

				if (item.role === "slider") {
					this.updateSlider(/** @type {HTMLInputElement} */ (element), item);
				}
			}

			if (item.pressable || item.role === "slider" || item.role === "textbox") {
				element.setAttribute("aria-disabled", String(item.disabled));

				if (element instanceof HTMLButtonElement) {
					element.disabled = item.disabled;
				}
			}

			// 前のボタンに残ると、空白キーでそのボタンが押される。
			if (item.role !== "textbox" && item.focused && !item.disabled) {
				focused = element;
			}

			isEditing ||= item.role === "textbox" && item.focused;
		}

		for (const [key, element] of this.elements) {
			if (!next.has(key)) {
				element.remove();
			}
		}

		// 編集中の欄を挿入し直すとフォーカスや変換範囲を失う。他の要素だけを後ろから並べる。
		/** @type {HTMLElement | null} */
		let before = null;

		for (const element of Array.from(next.values()).reverse()) {
			if (element !== document.activeElement
				&& (!element.isConnected || element.nextElementSibling !== before)) {
				this.root.insertBefore(element, before);
			}

			before = element;
		}

		this.elements = next;

		// 支援技術が自分で移したフォーカスは奪わない。Engine に合わせて移したものだけを外す。
		if (!focused && !isEditing && this.focused && this.focused === document.activeElement) {
			this.actions.releaseFocus?.();
		}

		this.focused = focused;

		if (focused && focused !== document.activeElement && document.hasFocus()) {
			focused.focus({ preventScroll: true });
		}
	}
}
