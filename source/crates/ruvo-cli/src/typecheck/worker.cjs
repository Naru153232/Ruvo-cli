/**
 * 開発時の型検査。公式 TypeScript コンパイラの解析結果を同じプロセスで再利用する。
 * アプリのコードは実行せず、ディスクにも出力しない。
 */
"use strict";

const path = require("node:path");
const readline = require("node:readline");
const ts = require(process.argv[1]);
const root = process.cwd();
const config = path.join(root, "tsconfig.json");
let previous;

/** UTF-16 で返る列番号を、Rust の構文診断と同じ Unicode 文字単位にそろえる。 */
function diagnostic(error) {
	const message = "TS" + error.code + " " + ts.flattenDiagnosticMessageText(error.messageText, "\n");
	const file = error.file ? path.relative(root, error.file.fileName).split(path.sep).join("/") : "tsconfig.json";

	if (!error.file || error.start === undefined) {
		return { file, message };
	}

	const { line, character } = error.file.getLineAndCharacterOfPosition(error.start);
	const prefix = error.file.text.slice(error.start - character, error.start);

	return { file, line: line + 1, column: [...prefix].length + 1, message };
}

/** 設定や対象ファイルの追加・削除も毎回確認し、変更したソースの型を検査する。 */
function check() {
	const parsed = ts.readConfigFile(config, ts.sys.readFile);

	if (parsed.error) {
		return [diagnostic(parsed.error)];
	}

	const project = ts.parseJsonConfigFileContent(parsed.config, ts.sys, root, { noEmit: true }, config);

	if (project.errors.length) {
		return project.errors.map(diagnostic);
	}

	const host = ts.createIncrementalCompilerHost(project.options);
	const program = ts.createSemanticDiagnosticsBuilderProgram(
		project.fileNames, project.options, host, previous, undefined, project.projectReferences,
	);

	previous = program;
	const issues = [
		...program.getConfigFileParsingDiagnostics(),
		...program.getOptionsDiagnostics(),
		...program.getGlobalDiagnostics(),
		...program.getSyntacticDiagnostics(),
		...program.getSemanticDiagnostics(),
	];

	return issues.filter((d) => d.category === ts.DiagnosticCategory.Error).slice(0, 30).map(diagnostic);
}

// 要求と応答を 1 行ずつ対応させる。診断に改行があっても JSON の中に閉じ込める。
readline.createInterface({ input: process.stdin }).on("line", () => {
	try {
		process.stdout.write(JSON.stringify(check()) + "\n");
	} catch (error) {
		previous = undefined;
		process.stdout.write(JSON.stringify([{ file: "tsconfig.json", message: String(error) }]) + "\n");
	}
});
