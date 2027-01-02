/**
 * 画面全体に、開発者向けの診断を「コピー」「閉じる」「再読み込み」のボタンと一緒に表示する。
 */

const element = /** @type {HTMLElement} */ (document.getElementById("ruvo-diagnostics"));

const japanese = navigator.language.startsWith("ja");

/**
 * ボタンを1つ作る。
 *
 * @param {string} label ボタンの文字
 * @param {() => void} action 押したときの処理
 */
function button(label, action) {
	const made = document.createElement("button");

	made.type = "button";
	made.textContent = label;
	made.addEventListener("click", action);
	return made;
}

/**
 * 診断の全文をクリップボードに写し、結果をボタンの文字で知らせる。
 * 書けない環境では文を選択し、OS の操作で写せるようにする。
 *
 * @param {HTMLElement} text 診断の文
 * @param {HTMLButtonElement} pressed 押したボタン
 */
async function copy(text, pressed) {
	try {
		await navigator.clipboard.writeText(text.textContent ?? "");
		pressed.textContent = japanese ? "コピーしました" : "Copied";
	} catch {
		getSelection()?.selectAllChildren(text);
		pressed.textContent = japanese ? "選択しました" : "Selected";
	}
}

/**
 * 診断を表示する。null を渡すと消す。
 *
 * @param {string | null} message 表示する文。HTML としては解釈しない
 */
export function showDiagnostic(message) {
	element.hidden = !message;

	if (!message) {
		element.replaceChildren();
		return;
	}

	const text = document.createElement("pre");
	const actions = document.createElement("div");

	text.textContent = message;

	const copier = button(japanese ? "コピー" : "Copy", () => copy(text, copier));

	actions.append(
		copier,
		button(japanese ? "閉じる" : "Dismiss", () => showDiagnostic(null)),
		button(japanese ? "再読み込み" : "Reload", () => location.reload()),
	);
	element.replaceChildren(text, actions);
}
