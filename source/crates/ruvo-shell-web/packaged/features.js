/**
 * アプリが使う機能だけに必要な関数。追加の機能がないときに使う。
 *
 * 機能を使うアプリでは、`ruvo build` がこのファイルを置き換える。
 */

/**
 * wasm に追加で渡す関数はない。
 *
 * @returns {import("./wasm-host.js").ImportTable} 空の一覧
 */
export function imports() {
	return {};
}
