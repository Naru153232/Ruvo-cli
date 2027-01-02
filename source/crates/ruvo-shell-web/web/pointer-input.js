/**
 * マウス、タッチ、ペンの入力を Engine の共通ポインターイベントとして渡す。
 *
 * 主な機能
 * - pointerId ごとの押下、移動、解放、取り消し
 * - ホイールとトラックパッドのスクロール
 * - 長押しで出るブラウザのメニューの抑止
 */

import { modifierBits } from "./keyboard-input.js";

export const POINTER_DOWN = 0;
export const POINTER_MOVE = 1;
export const POINTER_UP = 2;
export const POINTER_CANCEL = 3;
export const POINTER_LEAVE = 4;

/** 押した指やボタンが離れるまでを区別する種類。src/wasm/exports.rs と一致させること。 */
const KINDS = { mouse: 0, touch: 1, pen: 2 };
const LINE_HEIGHT = 16;

/**
 * @typedef {object} PointerInput 座標は描画面の左上からの CSS ピクセル
 * @property {number} phase POINTER_DOWN などの値
 * @property {number} id 同時に触れている指を区別する番号
 * @property {number} kind 0 マウス、1 タッチ、2 ペン
 * @property {number} x 横位置
 * @property {number} y 縦位置
 * @property {number} button 変化したボタン。なければ -1
 * @property {number} modifiers 押されている修飾キー
 * @property {number} pressure ペンの筆圧。0 から 1。ペン以外は 0
 * @property {number} tiltX ペンの横の傾き（度）
 * @property {number} tiltY ペンの縦の傾き（度）
 */

/**
 * @typedef {object} WheelInput
 * @property {number} x 横位置
 * @property {number} y 縦位置
 * @property {number} deltaX 横の移動量（CSS ピクセル）
 * @property {number} deltaY 縦の移動量（CSS ピクセル）
 */

/**
 * ホイールの移動量を CSS ピクセルに直す。Firefox は行単位で報告することがある。
 *
 * @param {number} delta 移動量
 * @param {number} mode WheelEvent.deltaMode の値
 * @param {number} pageSize 1 ページとみなす長さ
 * @returns {number} CSS ピクセルの移動量
 */
export function wheelPixels(delta, mode, pageSize) {
	if (mode === WheelEvent.DOM_DELTA_LINE) {
		return delta * LINE_HEIGHT;
	}

	return mode === WheelEvent.DOM_DELTA_PAGE ? delta * pageSize : delta;
}

/**
 * 描画面のポインター入力を監視する。
 *
 * @param {HTMLElement} target イベントを受ける要素
 * @param {{ onPointer: (input: PointerInput) => void, onWheel: (input: WheelInput) => boolean | void, isMenuUsed: () => boolean }} handlers 通知先
 * @param {AbortSignal} [signal] ホスト停止時に監視を終える
 * @param {HTMLElement} [origin] 座標の原点にする要素。省けば `target`
 */
export function watchPointer(target, handlers, signal, origin = target) {
	/**
	 * スクロールする要素のスクロールバーを押したかを返す。バーの操作はブラウザに任せる。
	 *
	 * @param {MouseEvent} event 元のイベント
	 * @returns {boolean} バーの上なら true
	 */
	const onScrollbar = (event) => target !== origin
		&& event.clientX - target.getBoundingClientRect().left >= target.clientWidth;
	const isApple = /Mac/.test(navigator.platform);
	/** @type {string} 長押しのメニューをタッチのときだけ止めるために覚えておく。 */
	let lastType = "mouse";
	/**
	 * イベントの位置を描画面の座標に直す。
	 *
	 * @param {MouseEvent} event 元のイベント
	 * @returns {{ x: number, y: number }} 描画面の座標
	 */
	const locate = (event) => {
		const bounds = origin.getBoundingClientRect();

		return { x: event.clientX - bounds.left, y: event.clientY - bounds.top };
	};
	/**
	 * ある種類のイベントを Engine に渡す処理を作る。
	 *
	 * @param {number} phase POINTER_DOWN などの値
	 * @returns {(event: PointerEvent) => void} イベントの処理
	 */
	const forward = (phase) => (event) => {
		lastType = event.pointerType;

		if (phase === POINTER_DOWN) {
			if (onScrollbar(event)) {
				return;
			}

			// 描画面の外で離しても、解放が届くようにする。
			target.setPointerCapture(event.pointerId);
		}

		const kind = KINDS[/** @type {keyof typeof KINDS} */ (event.pointerType)] ?? KINDS.mouse;
		const { pointerId: id } = event;
		// macOS では、Control を押しながらのクリックが右クリックになる。
		const button = isApple && event.button === 0 && event.ctrlKey ? 2 : event.button;
		const modifiers = modifierBits(event);

		const pen = {
			// ブラウザは、マウスや指にも決まった筆圧を返す。
			pressure: kind === KINDS.pen ? event.pressure : 0,
			tiltX: event.tiltX ?? 0,
			tiltY: event.tiltY ?? 0,
		};

		handlers.onPointer({ phase, id, kind, button, modifiers, ...pen, ...locate(event) });
	};

	target.addEventListener("pointerdown", forward(POINTER_DOWN), { signal });
	target.addEventListener("pointermove", forward(POINTER_MOVE), { signal });
	target.addEventListener("pointerup", forward(POINTER_UP), { signal });
	target.addEventListener("pointercancel", forward(POINTER_CANCEL), { signal });
	target.addEventListener("pointerleave", (event) => {
		// 指は離すたびに leave も届く。Engine の leave はマウスのためのもの。
		if (event.pointerType === "mouse") {
			forward(POINTER_LEAVE)(event);
		}
	}, { signal });
	// フォーカスは Engine が決める。既定の動作は文字入力用の要素からフォーカスを奪う。
	target.addEventListener("mousedown", (event) => {
		if (!onScrollbar(event)) {
			event.preventDefault();
		}
	}, { signal });
	target.addEventListener("contextmenu", (event) => {
		// アプリがメニューを開いたときは、ブラウザのメニューを重ねない。
		if (lastType !== "mouse" || handlers.isMenuUsed()) {
			event.preventDefault();
		}
	}, { signal });
	watchWheel(target, locate, handlers.onWheel, signal);
}

/**
 * ホイールを監視する。Ctrl を伴うものはブラウザの拡大操作なので渡さない。
 *
 * @param {HTMLElement} target イベントを受ける要素
 * @param {(event: MouseEvent) => { x: number, y: number }} locate 位置の変換
 * @param {(input: WheelInput) => boolean | void} onWheel 通知先。false を返したら、ブラウザのスクロールに任せる
 * @param {AbortSignal} [signal] ホスト停止時に監視を終える
 */
function watchWheel(target, locate, onWheel, signal) {
	/**
	 * 移動量をそろえて渡す。
	 *
	 * @param {WheelEvent} event 元のイベント
	 */
	const handleWheel = (event) => {
		if (event.ctrlKey) {
			return;
		}

		// ピクセルと行の換算は枠の寸法に依存しないので、ページ単位のときだけ読む。
		const mode = event.deltaMode;
		const page = mode === WheelEvent.DOM_DELTA_PAGE;
		const used = onWheel({
			...locate(event),
			deltaX: wheelPixels(event.deltaX, mode, page ? target.clientWidth : 0),
			deltaY: wheelPixels(event.deltaY, mode, page ? target.clientHeight : 0),
		});

		if (used !== false) {
			event.preventDefault();
		}
	};

	target.addEventListener("wheel", handleWheel, { passive: false, signal });
}
