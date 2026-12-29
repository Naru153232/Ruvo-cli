/**
 * 配布用の起動処理。ビルドで確定したアプリと素材だけを読み込む。
 */

import { showDiagnostic } from "./diagnostics.js";
import { openPath } from "./entry-path.js";
import { imports } from "./features.js";
import { mount } from "./surface.js";

/** 同梱ファイルを同じディレクトリから読み込んで画面を表示する。 */
async function start() {
	const resources = fetch(new URL("resources.json", import.meta.url));
	const [response] = await Promise.all([resources, import("./application.js")]);

	if (!response.ok) {
		throw new Error((navigator.language.startsWith("ja") ? `素材を読み込めません（${response.status}）` : `Cannot load the assets (${response.status})`));
	}

	openPath();
	await mount(await response.text(), { imports });
}

start().catch((error) => {
	console.error(error);
	showDiagnostic(String(error));
});
