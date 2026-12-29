/**
 * 開発サーバーから届いたモジュールを、ページのグローバルで評価する。同梱版には含めない。
 *
 * WebKit は評価したコードに付けた名前をスタックに出さず、例外の行番号だけを残す。
 * そのブラウザではモジュールごとに重ならない行番号で評価し、行番号からファイルを割り出す。
 */

/** 行番号の範囲を割り当てる単位。編集で行が増えても、同じ範囲に収まりやすくする。 */
const LINES_PER_BLOCK = 1024;

/** モジュールと、評価に使う行番号の対応。 */
export class LineMap {
	/** 割り当てのない状態で始める。 */
	constructor() {
		/** @type {{ name: string, start: number, size: number }[]} 始まりの行の順 */
		this.blocks = [];
		this.end = 0;
	}

	/**
	 * モジュールの前に入れる空行の数を決める。入りきらなくなったときだけ、別の範囲に移す。
	 *
	 * 移した後も前の範囲を残すのは、更新前の関数がまだ呼ばれることがあるため。
	 *
	 * @param {string} name モジュールの名前
	 * @param {string} code スクリプト
	 * @returns {number} 空行の数
	 */
	reserve(name, code) {
		const lines = code.split("\n").length;
		const known = this.blocks.filter((block) => block.name === name).at(-1);

		if (known && lines <= known.size) {
			return known.start;
		}

		const start = this.end;
		const size = Math.ceil(lines / LINES_PER_BLOCK) * LINES_PER_BLOCK;

		this.blocks.push({ name, start, size });
		this.end += size;
		return start;
	}

	/**
	 * 評価したときの行番号を、モジュールの中の位置に戻す。
	 *
	 * @param {number} line 1 から数えた行番号
	 * @returns {{ name: string, line: number } | null} 割り当てのない行なら null
	 */
	find(line) {
		const block = this.blocks.find(({ start, size }) => line > start && line <= start + size);

		return block ? { name: block.name, line: line - block.start } : null;
	}

	/**
	 * スタックの先頭に、割り出した位置を加える。
	 *
	 * @param {any} error 投げられた例外。`line`、`column`、`sourceURL` は WebKit だけにある
	 * @returns {string} スタック
	 */
	describe(error) {
		const stack = String(error.stack ?? "");
		// 配信されたファイルで起きた例外には URL があり、行番号もそのファイルのもの。
		const place = error.sourceURL ? null : this.find(error.line);

		return place ? `@${place.name}:${place.line}:${error.column}\n${stack}` : stack;
	}
}

/**
 * グローバルで評価する。
 *
 * @param {string} name エラーの位置と開発者ツールに出す名前
 * @param {string} code スクリプト
 */
function run(name, code) {
	// 変数に入れて呼ぶと、この関数のスコープではなくグローバルで評価される。
	const globalEval = eval;

	globalEval(`${code}\n//# sourceURL=${name}`);
}

/**
 * 評価したコードの名前が、スタックに出るブラウザかを調べる。
 *
 * @returns {boolean} 出るなら true
 */
function hasNamesInStack() {
	const name = "ruvo:probe";

	try {
		run(name, "throw new Error()");
	} catch (error) {
		return String(/** @type {Error} */ (error).stack).includes(name);
	}

	return false;
}

/**
 * このブラウザに合った評価の方法を用意する。
 *
 * @returns {(name: string, code: string) => void} 名前とスクリプトを受け取って評価する関数
 */
export function createEvaluator() {
	if (hasNamesInStack()) {
		return run;
	}

	const lines = new LineMap();

	// 共通の JS は、例外の位置を読むときにこれを呼ぶ。
	/** @type {any} */ (globalThis).__ruvoStack = (/** @type {unknown} */ error) => lines.describe(error);
	return (name, code) => run(name, "\n".repeat(lines.reserve(name, code)) + code);
}
