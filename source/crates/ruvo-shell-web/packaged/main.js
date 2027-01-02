/**
 * 配布用の起動処理。ビルドで確定したアプリと素材だけを読み込む。
 */

/**
 * 小さい起動用の JS が届くより先に、大きい Wasm の転送を始める。
 *
 * @param {AbortSignal} signal 起動の中断を伝える
 */
async function loadEngine(signal) {
	const url = new URL("ruvo-shell-web.wasm", import.meta.url);
	const [response, { compileResponse }] = await Promise.all([
		fetch(url, { signal }),
		import("./engine.js"),
	]);

	return compileResponse(response, url);
}

/**
 * Engine の取得中に素材の本文まで読み終える。
 *
 * @param {AbortSignal} signal 起動の中断を伝える
 * @returns {Promise<string>} 素材とスタイルの JSON
 */
async function loadResources(signal) {
	const response = await fetch(new URL("resources.json", import.meta.url), { signal });

	if (!response.ok) {
		const message = navigator.language.startsWith("ja")
			? `素材を読み込めません（${response.status}）`
			: `Cannot load the assets (${response.status})`;

		throw new Error(message);
	}

	return response.text();
}

/**
 * 起動用のファイルを読めなかった場合も、再読み込みできるようにする。
 *
 * @param {unknown} error 最初に起きたエラー
 */
async function report(error) {
	console.error(error);

	try {
		const { showDiagnostic } = await import("./diagnostics.js");

		showDiagnostic(String(error));
	} catch {
		// 診断用のファイル自体が届かなかった。外部の部品に頼らずに表示する。
		const target = document.getElementById("ruvo-diagnostics");
		const text = document.createElement("pre");
		const retry = document.createElement("button");

		text.textContent = String(error);
		retry.textContent = navigator.language.startsWith("ja") ? "再読み込み" : "Reload";
		retry.addEventListener("click", () => location.reload());

		if (target) {
			target.replaceChildren(text, retry);
			target.hidden = false;
		}
	}
}

/** 読み込みを並行して始め、アプリの登録とホストの準備が両方終わってから起動する。 */
async function start() {
	const loading = new AbortController();

	try {
		const [module, initial, { mount }, { imports }, { openPath }] = await Promise.all([
			loadEngine(loading.signal),
			loadResources(loading.signal),
			import("./surface.js"),
			import("./features.js"),
			import("./entry-path.js"),
			import("./application.js"),
		]);

		openPath();
		await mount(initial, { imports, module });
	} catch (error) {
		loading.abort();
		await report(error);
	}
}

void start();
