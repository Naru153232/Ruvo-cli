/**
 * キー入力を Engine に渡す。文字の入力は text-input.js が扱う。
 *
 * 主な機能
 * - キーの押下と解放
 * - IME が処理中のキーの除外
 * - ブラウザのショートカットの維持
 * - 複数行の入力欄でのキャレットの移動先の判断
 * - 元に戻す、やり直す、すべて選ぶキーの判断
 */

const SHIFT = 1;
const CTRL = 2;
const ALT = 4;
const META = 8;
/** IME が処理したキーの keyCode。isComposing より先に届くブラウザがある。 */
const IME_KEY_CODE = 229;

/** キャレットの移動先。並びは src/wasm/exports.rs の ruvo_move_caret と一致させること。 */
const MOTIONS = [
	"left", "right", "wordLeft", "wordRight", "lineStart", "lineEnd", "up", "down", "textStart", "textEnd",
];

/** 修飾キーのないときの移動先。 */
const PLAIN_MOTIONS = new Map([
	["ArrowLeft", "left"], ["ArrowRight", "right"], ["ArrowUp", "up"], ["ArrowDown", "down"],
	["Home", "lineStart"], ["End", "lineEnd"],
]);

/** Apple の OS で Option を押したときの移動先。 */
const OPTION_MOTIONS = new Map([["ArrowLeft", "wordLeft"], ["ArrowRight", "wordRight"]]);

/** Apple の OS で Command を押したときの移動先。 */
const COMMAND_MOTIONS = new Map([
	["ArrowLeft", "lineStart"], ["ArrowRight", "lineEnd"], ["ArrowUp", "textStart"], ["ArrowDown", "textEnd"],
]);

/** ほかの OS で Ctrl を押したときの移動先。 */
const CONTROL_MOTIONS = new Map([
	["ArrowLeft", "wordLeft"], ["ArrowRight", "wordRight"], ["Home", "textStart"], ["End", "textEnd"],
]);

/**
 * キーに対応する、キャレットの移動先の番号を返す。
 *
 * 修飾キーの意味は OS で違う。Windows の Alt と左矢印のように、ブラウザが使うものは対象にしない。
 *
 * @param {KeyboardEvent} event 元のイベント
 * @param {boolean} isApple macOS か iOS か
 * @returns {number} 移動のキーでなければ -1
 */
export function caretMotion(event, isApple) {
	const bits = modifierBits(event) & ~SHIFT;
	const word = isApple ? OPTION_MOTIONS : CONTROL_MOTIONS;
	/** @type {Map<number, Map<string, string>>} */
	const tables = new Map([[0, PLAIN_MOTIONS], [isApple ? ALT : CTRL, word]]);

	if (isApple) {
		tables.set(META, COMMAND_MOTIONS);
	}

	return MOTIONS.indexOf(tables.get(bits)?.get(event.key) ?? "");
}

/**
 * すべてを選ぶキーかを返す。
 *
 * @param {KeyboardEvent} event 元のイベント
 * @param {boolean} isApple macOS か iOS か
 * @returns {boolean} 選ぶキーなら true
 */
export function isSelectAll(event, isApple) {
	return event.key.toLowerCase() === "a" && modifierBits(event) === (isApple ? META : CTRL);
}

/**
 * 編集を元に戻すキーか、やり直すキーかを返す。
 *
 * @param {KeyboardEvent} event 元のイベント
 * @param {boolean} isApple macOS か iOS か
 * @returns {"undo" | "redo" | null} どちらでもなければ null
 */
export function historyAction(event, isApple) {
	const bits = modifierBits(event);
	const command = isApple ? META : CTRL;
	const key = event.key.toLowerCase();

	if (key === "z" && bits === command) {
		return "undo";
	}

	if (key === "z" && bits === (command | SHIFT)) {
		return "redo";
	}

	return !isApple && key === "y" && bits === CTRL ? "redo" : null;
}

/**
 * 修飾キーを 1 つの数にまとめる。
 *
 * @param {KeyboardEvent | MouseEvent} event 元のイベント
 * @returns {number} 押されている修飾キーのビット和
 */
export function modifierBits(event) {
	return (
		(event.shiftKey ? SHIFT : 0) |
		(event.ctrlKey ? CTRL : 0) |
		(event.altKey ? ALT : 0) |
		(event.metaKey ? META : 0)
	);
}

/**
 * キー入力を監視する。
 *
 * @param {(event: KeyboardEvent, isDown: boolean) => boolean} onKey 通知先。処理したら true を返す
 * @param {AbortSignal} [signal] ホスト停止時に監視を終える
 */
export function watchKeyboard(onKey, signal) {
	/**
	 * Engine が処理したキーだけ、ブラウザの既定の動作を止める。
	 *
	 * @param {KeyboardEvent} event 元のイベント
	 */
	const handleKey = (event) => {
		if (event.isComposing || event.keyCode === IME_KEY_CODE) {
			return;
		}

		if (onKey(event, event.type === "keydown")) {
			event.preventDefault();
		}
	};

	window.addEventListener("keydown", handleKey, { signal });
	window.addEventListener("keyup", handleKey, { signal });
}
