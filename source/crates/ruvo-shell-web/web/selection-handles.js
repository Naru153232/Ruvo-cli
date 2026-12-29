/**
 * 指で選んだ文字の両端につまみを、近くにコピーのメニューを出す。
 *
 * 文字の選択と塗りは Engine が行う。ここでは両端の位置を受け取り、動かした先を返すだけにする。
 *
 * 主な機能
 * - 選択範囲を広げたり縮めたりするつまみ
 * - コピーと、すべてを選ぶ操作のメニュー
 * - マウスで選んだときと、指で触れている間の非表示
 */

import { POINTER_CANCEL, POINTER_DOWN, POINTER_UP } from "./pointer-input.js";

/** 指で押しやすいつまみの大きさ（CSS ピクセル）。見える部分は host.css で小さくする。 */
const HANDLE_SIZE = 44;
/** 画面の端とメニュー、文字とメニューの間隔。 */
const MARGIN = 8;
const TOUCH = 1;

/** メニューの言葉。日本語の環境以外では英語にする。 */
const LABELS = navigator.language.startsWith("ja")
	? { copy: "コピー", selectAll: "すべて選択" }
	: { copy: "Copy", selectAll: "Select all" };

/**
 * @typedef {object} Caret 文字の境目に置いた縦線の位置。描画面の左上からの CSS ピクセル
 * @property {number} x 横位置
 * @property {number} y 上端
 * @property {number} height 高さ
 */

/**
 * @typedef {object} SelectionActions Engine に頼む操作
 * @property {(isEnd: boolean) => void} hold 動かす端を決める
 * @property {(x: number, y: number) => void} extend 決めた端を動かす
 * @property {() => void} copy 選んだ文字をコピーする
 * @property {() => void} selectAll すべての文字を選ぶ
 */

/** 選択範囲のつまみとメニュー。 */
export class SelectionHandles {
	/**
	 * 要素を作り、隠しておく。
	 *
	 * @param {SelectionActions} actions 操作の通知先
	 */
	constructor(actions) {
		this.actions = actions;
		/** @type {Caret[]} 先頭と末尾。選んでいなければ空。 */
		this.ends = [];
		this.isTouch = false;
		this.isMenuHidden = true;
		/** @type {HTMLElement | null} 指で動かしているつまみ。 */
		this.held = null;
		/** 動かしているつまみが指す点。 */
		this.point = { x: 0, y: 0 };
		this.root = document.createElement("div");
		this.root.id = "ruvo-selection";
		// 読み上げでは、同じ文字を読み上げ用の要素から選べる。
		this.root.setAttribute("aria-hidden", "true");
		this.handles = [this.createHandle(false), this.createHandle(true)];
		this.menu = document.createElement("div");
		this.menu.className = "ruvo-selection-menu";
		this.menu.append(
			this.createButton(LABELS.copy, () => {
				actions.copy();
				this.isMenuHidden = true;
				this.place();
			}),
			this.createButton(LABELS.selectAll, () => actions.selectAll()),
		);
		this.root.append(...this.handles, this.menu);
		// 押しても、入力欄や描画面からフォーカスを奪わない。
		this.root.addEventListener("mousedown", (event) => event.preventDefault());
		this.root.addEventListener("contextmenu", (event) => event.preventDefault());
		document.body.append(this.root);
		this.place();
	}

	/**
	 * メニューのボタンを作る。
	 *
	 * @param {string} label 表示する言葉
	 * @param {() => void} onClick 押したときの処理
	 * @returns {HTMLButtonElement} 作ったボタン
	 */
	createButton(label, onClick) {
		const button = document.createElement("button");

		button.type = "button";
		button.tabIndex = -1;
		button.textContent = label;
		button.addEventListener("click", onClick);
		return button;
	}

	/**
	 * つまみを作り、指の動きを監視する。
	 *
	 * @param {boolean} isEnd 末尾のつまみか
	 * @returns {HTMLElement} 作ったつまみ
	 */
	createHandle(isEnd) {
		const handle = document.createElement("div");
		let gap = { x: 0, y: 0 };

		handle.className = "ruvo-selection-handle";
		handle.addEventListener("pointerdown", (event) => {
			const caret = this.ends[isEnd ? 1 : 0];

			if (this.held || !caret) {
				return;
			}

			handle.setPointerCapture(event.pointerId);
			// つまみは文字の下にあるので、指と文字の間の距離を保って動かす。
			gap = {
				x: caret.x - event.clientX,
				y: caret.y + caret.height / 2 - event.clientY,
			};
			this.held = handle;
			this.point = { x: caret.x, y: caret.y };
			this.actions.hold(isEnd);
			this.place();
		});
		handle.addEventListener("pointermove", (event) => {
			if (this.held !== handle) {
				return;
			}

			this.point = { x: event.clientX + gap.x, y: event.clientY + gap.y };
			this.actions.extend(this.point.x, this.point.y);
		});

		/** 指が離れたら、メニューを出し直す。 */
		const release = () => {
			if (this.held === handle) {
				this.held = null;
				this.isMenuHidden = false;
				this.place();
			}
		};

		handle.addEventListener("pointerup", release);
		handle.addEventListener("pointercancel", release);
		return handle;
	}

	/**
	 * 描画面に触れた指やマウスの状態を受け取る。
	 *
	 * @param {number} kind 0 マウス、1 タッチ、2 ペン
	 * @param {number} phase POINTER_DOWN などの値
	 */
	handlePointer(kind, phase) {
		if (phase === POINTER_DOWN) {
			this.isTouch = kind === TOUCH;
			this.isMenuHidden = true;
		} else if (kind === TOUCH && (phase === POINTER_UP || phase === POINTER_CANCEL)) {
			this.isMenuHidden = false;
		} else {
			return;
		}

		this.place();
	}

	/**
	 * 選択範囲の両端の変化を受け取る。
	 *
	 * @param {Caret[]} ends 先頭と末尾。選択が終わったら空
	 */
	update(ends) {
		this.ends = ends;
		this.place();
	}

	/** つまみとメニューを、今の選択範囲に合わせて置く。 */
	place() {
		const [start, end] = this.ends;

		this.root.hidden = !this.isTouch || !start || !end;

		if (this.root.hidden) {
			// 隠した要素には、指が離れた通知が届かない。
			this.held = null;
			return;
		}

		// 動かしているつまみを指の側に置き、もう一方を反対の端に置く。
		const isStartHandle = this.held === this.handles[0];
		const isSwapped = this.held !== null && this.isHeldAtStart(start, end) !== isStartHandle;
		const order = isSwapped ? [end, start] : [start, end];

		this.handles.forEach((handle, index) => {
			const caret = order[index];
			const top = Math.min(caret.y + caret.height, window.innerHeight - HANDLE_SIZE / 2);

			handle.style.transform = `translate(${caret.x - HANDLE_SIZE / 2}px, ${top}px)`;
		});
		this.menu.hidden = this.isMenuHidden || this.held !== null;

		if (!this.menu.hidden) {
			this.placeMenu(start, end);
		}
	}

	/**
	 * 動かしている端が、選択範囲の先頭の側にあるかを返す。
	 *
	 * つまみが反対の端を追い越すと、Engine の先頭と末尾が入れ替わる。
	 *
	 * @param {Caret} start 先頭
	 * @param {Caret} end 末尾
	 * @returns {boolean} 先頭に近ければ true
	 */
	isHeldAtStart(start, end) {
		/**
		 * 動かしている点からの遠さを求める。別の行にあるときは、行の違いを優先する。
		 *
		 * @param {Caret} caret 比べる端
		 * @returns {number} 大きいほど遠い
		 */
		const distance = (caret) => {
			const vertical = Math.max(caret.y - this.point.y, this.point.y - caret.y - caret.height, 0);

			return vertical * window.innerWidth + Math.abs(caret.x - this.point.x);
		};

		return distance(start) < distance(end);
	}

	/**
	 * メニューを選択範囲の上に置く。上に入らなければ、つまみの下に置く。
	 *
	 * @param {Caret} start 先頭
	 * @param {Caret} end 末尾
	 */
	placeMenu(start, end) {
		const { offsetWidth: width, offsetHeight: height } = this.menu;
		const middle = start.y === end.y ? (start.x + end.x) / 2 : window.innerWidth / 2;
		const above = Math.min(start.y, end.y) - height - MARGIN;
		const below = Math.max(start.y + start.height, end.y + end.height) + HANDLE_SIZE;
		const x = Math.min(middle - width / 2, window.innerWidth - width - MARGIN);
		const y = Math.min(above >= MARGIN ? above : below, window.innerHeight - height - MARGIN);

		this.menu.style.transform = `translate(${Math.max(x, MARGIN)}px, ${Math.max(y, MARGIN)}px)`;
	}
}
