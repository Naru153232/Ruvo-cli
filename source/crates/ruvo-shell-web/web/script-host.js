/**
 * アプリの JS をページのグローバルで動かし、エラーの位置を読み取る。
 *
 * 主な機能
 * - 共通の JS の関数の呼び出し
 * - ブラウザごとに違うスタックの書式からの位置の取得
 */

/** エラーの項目を区切る文字。src/wasm/js.rs と一致させること。 */
const SEPARATOR = "\u001f";

/** 1 行のスタックの末尾にある「場所:行:列」。括弧は Chrome だけが付ける。 */
const LOCATION = /(?:\(|@|\bat )([^()@]+?):(\d+):(\d+)\)?$/;

/**
 * スタックから、アプリのコードを指す最初の位置を探す。
 *
 * ホスト自身のファイルは URL で現れ、評価したコードは付けた名前で現れることで区別する。
 *
 * @param {string} stack Error.stack の値
 * @returns {{ module: string, line: string, column: string } | null} なければ null
 */
export function findLocation(stack) {
	for (const text of stack.split("\n")) {
		const match = LOCATION.exec(text.trim());

		if (match && !/^(https?|file|wasm):|^<|\bwasm-function\b|^native/.test(match[1])) {
			return { module: match[1], line: match[2], column: match[3] };
		}
	}

	return null;
}

/**
 * 例外のスタックを読む。位置をスタックに出さないブラウザでは、開発用の処理が補う。
 *
 * @param {Error} error 例外
 * @returns {string} スタック
 */
function stackOf(error) {
	return /** @type {any} */ (globalThis).__ruvoStack?.(error) ?? error.stack ?? "";
}

/**
 * 例外を Rust 側が読む文字列にする。
 *
 * @param {unknown} error 投げられた値
 * @param {string} fallback 位置が分からないときに使うモジュール名
 * @returns {string} 文、モジュール、行、列
 */
export function encodeError(error, fallback) {
	const isError = error instanceof Error;
	const message = isError ? `${error.name}: ${error.message}` : String(error);
	const place = isError ? findLocation(stackOf(error)) : null;
	const fields = [message, place?.module ?? fallback, place?.line ?? "", place?.column ?? ""];

	return fields.map((field) => field.replaceAll(SEPARATOR, " ")).join(SEPARATOR);
}

/**
 * 共通の JS が用意した関数を呼ぶ。
 *
 * @param {string} name 関数の名前
 * @param {string} argument 引数
 * @returns {string} 戻り値。文字列でなければ空文字列
 */
export function call(name, argument) {
	const result = /** @type {any} */ (globalThis).__ruvoHost[name](argument);

	return typeof result === "string" ? result : "";
}
