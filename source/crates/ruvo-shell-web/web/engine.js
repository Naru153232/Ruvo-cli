/**
 * Web ホストの部品やアプリを待たず、届いた部分から Engine をコンパイルする。
 * このファイルを取り込むだけでは取得を始めない。
 */

/**
 * 画面との接続はホストがそろった後で行う。
 *
 * @param {AbortSignal} signal 起動が中断されたら、残りの取得も止める
 * @param {string | URL} [url] Engine の場所。標準ではこのファイルと同じ場所
 * @returns {Promise<WebAssembly.Module>} インスタンス化する前の Engine
 */
export async function compileEngine(signal, url = new URL("ruvo-shell-web.wasm", import.meta.url)) {
	return compileResponse(await fetch(url, { signal }), url);
}

/**
 * 入口がすでに取得を始めた場合も、応答の確認とコンパイルを共通にする。
 *
 * @param {Response} response 本文の読み出しを始めていない応答
 * @param {string | URL} url 取得を頼んだ場所
 * @returns {Promise<WebAssembly.Module>} コンパイルされた Engine
 */
export function compileResponse(response, url) {
	if (!response.ok) {
		const message = navigator.language.startsWith("ja")
			? `Engine を取得できません（${response.status}）: ${url}`
			: `Cannot fetch the engine (${response.status}): ${url}`;

		throw new Error(message);
	}

	return WebAssembly.compileStreaming(response);
}
