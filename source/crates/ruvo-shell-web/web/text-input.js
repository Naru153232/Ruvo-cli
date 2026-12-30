/**
 * IME を含む文字入力を、見えない input か textarea を通して受け取る。
 *
 * canvas は IME の入力先になれない。Engine の input がフォーカスされている間だけ要素を
 * 同じ位置に重ね、値と選択範囲を双方向にそろえる。
 *
 * 主な機能
 * - 変換中の文字列、確定、選択範囲の通知
 * - 変換候補とソフトウェアキーボードを出す位置の調整
 * - アプリ側での値の変更の反映
 * - メニューなどから元に戻す操作の通知
 */

/**
 * @typedef {object} TextEdit 位置は UTF-16 の単位
 * @property {string} value 変換中の文字を含む全体の値
 * @property {number} selectionStart 選択の始まり
 * @property {number} selectionEnd 選択の終わり
 * @property {boolean} isBackward キャレットが選択の始まりにあるか
 * @property {number} compositionStart 変換中の範囲の始まり。変換中でなければ -1
 * @property {number} compositionEnd 変換中の範囲の終わり。変換中でなければ -1
 */

/**
 * @typedef {object} TextInputHandlers
 * @property {(edit: TextEdit) => void} onEdit 値か選択範囲が変わったとき
 * @property {(isRedo: boolean) => void} onRestore 元に戻す操作か、やり直す操作をしたとき
 * @property {() => void} onBlur 欄がフォーカスを失ったとき
 */

/** Engine の TextInputKind の順に並べた inputmode。 */
const INPUT_MODES = ["text", "decimal", "email", "url", "tel", "search"];

/** 確定キーの表示、大文字化、自動入力の値。並びは src/wasm/app.rs の describe_hints と一致させること。 */
const ENTER_KEYS = ["enter", "done", "go", "next", "previous", "search", "send"];
const CAPITALIZE = ["none", "sentences", "words", "characters"];
const AUTOFILL = [
	"off", "username", "current-password", "new-password", "one-time-code", "name", "given-name",
	"family-name", "email", "tel", "url", "organization", "street-address", "address-level1",
	"address-level2", "postal-code", "country-name", "cc-number",
];

/**
 * キーボードや自動入力への希望を欄に付ける。指定がない項目は、欄の種類に合わせる。
 *
 * @param {HTMLInputElement} element 編集する欄
 * @param {number[]} hints 確定キー、大文字化、自動修正、自動入力の番号。指定がなければ -1
 * @param {{ mode: string, isSecure: boolean }} field 欄の種類
 */
function applyHints(element, [enterKey, capitalize, autocorrect, autofill], field) {
	const { mode, isSecure } = field;
	const isAddress = mode === "email" || mode === "url";
	const isCorrected = autocorrect === 1 || (autocorrect !== 0 && !isAddress && !isSecure);
	const isSentence = mode === "text" && !isSecure;

	element.enterKeyHint = ENTER_KEYS[enterKey] ?? (mode === "search" ? "search" : "");
	element.setAttribute(
		"autocapitalize",
		CAPITALIZE[capitalize] ?? (isSentence ? "sentences" : "none"),
	);
	element.setAttribute("autocorrect", isCorrected ? "on" : "off");
	// iOS は、綴りの確認を止めた欄では自動修正もしない。
	element.spellcheck = isCorrected;
	element.setAttribute("autocomplete", AUTOFILL[autofill] ?? "off");
}

/**
 * 変換中の文字列が占める範囲を求める。
 *
 * ブラウザは範囲を直接教えない。変換の開始位置にあるはずの文字列を確かめ、違えば
 * キャレットの手前を探す。Android は入力済みの単語をさかのぼって変換中に戻すため。
 *
 * @param {number} start 変換を始めた位置
 * @param {string} text 変換中の文字列
 * @param {string} value 値の全体
 * @param {number} caret 選択の終わり
 * @returns {[number, number]} 始まりと終わり。見つからなければ [-1, -1]
 */
export function compositionRange(start, text, value, caret) {
	const from = value.startsWith(text, start)
		? start
		: value.lastIndexOf(text, Math.max(caret - text.length, 0));

	return from < 0 ? [-1, -1] : [from, from + text.length];
}

/**
 * 値と選択範囲を、比べられる文字列にする。
 *
 * @param {string} value 値
 * @param {number} start 選択の始まり
 * @param {number} end 選択の終わり
 * @returns {string} 同じ状態なら同じになる文字列
 */
function describeState(value, start, end) {
	return `${start},${end},${value}`;
}

/**
 * キーボードと読み上げで共用する欄を作る。操作と移動順は共通 Engine が扱う。
 *
 * textarea も、ここで使う範囲では input と同じに扱える。違うのは種類を変えられないことだけ。
 *
 * @param {boolean} [isMultiline] 改行を入れられる欄か
 * @returns {HTMLInputElement} 作った欄
 */
export function createEditor(isMultiline = false) {
	const element = /** @type {HTMLInputElement} */ (
		document.createElement(isMultiline ? "textarea" : "input")
	);

	element.autocomplete = "off";
	element.spellcheck = false;
	element.setAttribute("autocapitalize", "off");
	element.setAttribute("autocorrect", "off");
	element.tabIndex = -1;
	return element;
}

/** 編集中の input 要素と Engine の状態をつなぐ。 */
export class TextInput {
	/**
	 * 要素を作り、監視を始める。
	 *
	 * @param {HTMLCanvasElement} canvas 編集していないときにフォーカスを戻す描画面
	 * @param {TextInputHandlers} handlers 通知先
	 */
	constructor(canvas, handlers) {
		this.canvas = canvas;
		this.handlers = handlers;
		this.isEditing = false;
		this.isMultiline = false;
		this.caretHeight = 0;
		this.isComposing = false;
		this.compositionStart = 0;
		this.compositionText = "";
		/** Engine と最後に一致した値と選択範囲。どちらが先に変えたかを見分ける。 */
		this.synced = "";
		// aria-hidden の領域など、公開する要素がない場合だけ専用の入力先を使う。
		this.fallback = this.createFallback(false);
		/** @type {HTMLInputElement | null} 複数行の欄に使うもの。必要になるまで作らない。 */
		this.multilineFallback = null;
		this.element = this.fallback;
		/** @type {AbortController | undefined} */
		this.events = undefined;
	}

	/**
	 * 読み上げに使わない、専用の入力先を作る。
	 *
	 * @param {boolean} isMultiline 改行を入れられる欄か
	 * @returns {HTMLInputElement} 隠した欄
	 */
	createFallback(isMultiline) {
		const element = createEditor(isMultiline);

		element.hidden = true;
		element.setAttribute("aria-hidden", "true");
		document.body.append(element);
		return element;
	}

	/**
	 * 専用の入力先かを返す。
	 *
	 * @param {HTMLInputElement} element 調べる欄
	 * @returns {boolean} 読み上げと共用しない欄なら true
	 */
	isFallback(element) {
		return element === this.fallback || element === this.multilineFallback;
	}

	/** この欄を編集中に限って IME、入力、選択範囲の変化を監視する。 */
	listen() {
		this.events = new AbortController();
		const { signal } = this.events;
		const { element } = this;

		element.addEventListener("compositionstart", () => {
			this.isComposing = true;
			this.compositionStart = element.selectionStart ?? 0;
			this.compositionText = "";
		}, { signal });
		element.addEventListener("compositionupdate", (event) => {
			this.compositionText = event.data;
		}, { signal });
		element.addEventListener("compositionend", () => {
			this.isComposing = false;
			// Safari は input の後に compositionend を出すので、確定をここでも伝える。
			this.notify();
		}, { signal });
		element.addEventListener("beforeinput", (event) => {
			// 履歴は Engine が持つ。ブラウザの履歴で戻すと、値が食い違う。
			if (event.inputType === "historyUndo" || event.inputType === "historyRedo") {
				event.preventDefault();
				this.handlers.onRestore(event.inputType === "historyRedo");
			}
		}, { signal });
		element.addEventListener("input", () => this.notify(), { signal });
		element.addEventListener("blur", () => this.handleBlur(), { signal });
		// 矢印キーやショートカットによる選択の変化は input を伴わない。
		document.addEventListener("selectionchange", () => {
			if (!this.isComposing && document.activeElement === element) {
				this.notify();
			}
		}, { signal });
	}

	/** 現在の値と選択範囲を Engine に伝える。 */
	notify() {
		if (!this.isEditing) {
			return;
		}

		const { value } = this.element;
		const selectionStart = this.element.selectionStart ?? value.length;
		const selectionEnd = this.element.selectionEnd ?? value.length;
		const isBackward = this.element.selectionDirection === "backward";
		const [compositionStart, compositionEnd] = this.isComposing
			? compositionRange(this.compositionStart, this.compositionText, value, selectionEnd)
			: [-1, -1];

		this.synced = describeState(value, selectionStart, selectionEnd);
		this.handlers.onEdit({
			value,
			selectionStart,
			selectionEnd,
			isBackward,
			compositionStart,
			compositionEnd,
		});
	}

	/**
	 * キーボードを閉じる操作などで要素がフォーカスを失ったことを伝える。
	 *
	 * Engine の入力欄はフォーカスされたままなので、もう一度押せば `start` が呼ばれる。
	 */
	handleBlur() {
		if (this.isEditing) {
			this.isComposing = false;
			this.handlers.onBlur();
		}
	}

	/**
	 * 編集を始めるか、続いている編集に Engine の状態を反映する。
	 *
	 * iOS Safari は利用者の操作の処理中でないとキーボードを出さない。
	 * そのため、ポインター入力を Engine に渡した呼び出しの中で同期に呼ばれる必要がある。
	 *
	 * @param {string} value 値
	 * @param {number[]} numbers 選択の始まりと終わり、キャレットの x、y、幅、高さ、種類、隠すか、複数行か、
	 *   確定キー、大文字化、自動修正、自動入力
	 * @param {HTMLInputElement | null} field 同じ要素番号で公開している編集欄
	 */
	start(value, numbers, field) {
		const [selectionStart, selectionEnd, x, y, width, height, kind, isSecure, isMultiline] = numbers;
		const hints = numbers.slice(9);
		const mode = INPUT_MODES[kind] ?? "text";

		this.caretHeight = height;

		if (isMultiline && !field) {
			this.multilineFallback ??= this.createFallback(true);
		}

		const next = field ?? (isMultiline ? this.multilineFallback : null) ?? this.fallback;

		if (!this.isEditing || this.element !== next) {
			this.release();
			this.element = next;
			this.isEditing = true;
			this.isMultiline = Boolean(isMultiline);
			next.id = "ruvo-text-input";
			next.hidden = false;
			this.listen();
		}

		if (this.isFallback(next)) {
			this.place(x, y, width, height);
		}

		// 変換中に値や種類を書き換えると、IME の変換が打ち切られる。
		if (this.isComposing) {
			return;
		}

		if (!this.isMultiline) {
			this.element.type = isSecure ? "password" : "text";
		}

		this.element.inputMode = mode;
		applyHints(this.element, hints, { mode, isSecure: Boolean(isSecure) });
		this.applyValue(value, selectionStart, selectionEnd);

		if (document.activeElement !== this.element) {
			this.element.focus({ preventScroll: true });
		}
	}

	/**
	 * 1 ページで動かす行数を返す。前のページの最後の行が残るようにする。
	 *
	 * @returns {number} 1 以上の行数
	 */
	pageLines() {
		const height = this.isFallback(this.element) ? 0 : this.element.clientHeight;

		return Math.max(1, Math.floor(height / Math.max(this.caretHeight, 1)) - 1);
	}

	/** 古い欄の入力や変換確定が次の欄へ届く前に、購読と非公開の値を片付ける。 */
	release() {
		if (!this.isEditing) {
			return;
		}

		this.events?.abort();
		this.events = undefined;
		this.isEditing = false;
		this.isMultiline = false;
		this.isComposing = false;
		this.compositionText = "";
		this.synced = "";
		const field = this.element;

		field.removeAttribute("id");

		if (this.isFallback(field) || field.type === "password") {
			field.value = "";
		}

		if (this.isFallback(field)) {
			field.hidden = true;
		}

		this.element = this.fallback;
	}

	/** ホスト停止時はフォーカスを戻さず、専用の入力先も手放す。 */
	dispose() {
		this.release();
		this.fallback.remove?.();
		this.multilineFallback?.remove();
	}

	/** 編集中の欄にフォーカスが残っている場合だけ描画面に戻す。 */
	stop() {
		const active = this.isEditing && document.activeElement === this.element;

		this.release();

		if (active) {
			this.canvas.focus({ preventScroll: true });
		}
	}

	/**
	 * 値と選択範囲を、Engine の側で変わったときだけ書き換える。
	 *
	 * 矢印キーによる選択の変化は遅れて通知される。その間に届いた Engine の古い状態で
	 * 書き換えると、利用者の操作が取り消されてしまう。
	 *
	 * @param {string} value 値
	 * @param {number} start 選択の始まり
	 * @param {number} end 選択の終わり
	 */
	applyValue(value, start, end) {
		const { element } = this;
		const state = describeState(value, start, end);

		if (state === this.synced) {
			return;
		}

		this.synced = state;

		if (element.value !== value) {
			element.value = value;
		}

		if (element.selectionStart !== start || element.selectionEnd !== end) {
			element.setSelectionRange(start, end);
		}
	}

	/**
	 * 変換候補がキャレットの近くに出るように要素を動かす。
	 *
	 * @param {number} x キャレットの左端
	 * @param {number} y キャレットの上端
	 * @param {number} width 幅
	 * @param {number} height 高さ
	 */
	place(x, y, width, height) {
		const { style } = this.element;

		style.left = `${x}px`;
		style.top = `${y}px`;
		style.width = `${Math.max(width, 1)}px`;
		style.height = `${Math.max(height, 1)}px`;
	}
}
