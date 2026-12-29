/**
 * 画面の下端に、開発者向けの診断を表示する。アプリの画面と状態には触れない。
 */

const element = /** @type {HTMLElement} */ (document.getElementById("ruvo-diagnostics"));

/**
 * 診断を表示する。null を渡すと消す。
 *
 * @param {string | null} message 表示する文。HTML としては解釈しない
 */
export function showDiagnostic(message) {
	element.textContent = message ?? "";
	element.hidden = !message;
}
