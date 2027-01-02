#!/usr/bin/env node
// npm の `ruvo` コマンド。Rust で作った本体を探して、引数と入出力をそのまま渡す。
// 公開した package は node_modules に入り型を除去できないため、ここだけ JavaScript で書く。

import { spawn, spawnSync } from "node:child_process";
import { closeSync, existsSync, openSync, readFileSync, readSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { delimiter, dirname, join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { localInstaller, localLauncher, physicalPath } from "./project.mjs";

/** 先頭が `#!` のファイル（この起動役や npm の代理スクリプト）を本体と取り違えないようにする。 */
function isNative(path) {
	try {
		const real = physicalPath(path);

		if (!statSync(real).isFile()) {
			return false;
		}

		const head = Buffer.alloc(2);
		const file = openSync(real, "r");

		try {
			readSync(file, head, 0, 2, 0);
		} finally {
			closeSync(file);
		}

		return head.toString() !== "#!";
	} catch {
		return false;
	}
}

/** この OS と CPU 向けの本体を持つ npm パッケージから探す。 */
function packagedBinary() {
	const name = process.platform === "win32" ? "ruvo.exe" : "ruvo";

	try {
		return createRequire(import.meta.url).resolve(`@ruvodev/cli-${process.platform}-${process.arch}/bin/${name}`);
	} catch {
		return undefined;
	}
}

/** グローバルの置き場所の形から分かる、この起動役を入れた道具。 */
function globalInstaller(file) {
	const path = process.platform === "win32" ? file.replaceAll("\\", "/").toLowerCase() : file;

	if (path.includes("/install/global/node_modules/")) {
		return "bun";
	}

	if (path.includes("/pnpm/global/")) {
		return "pnpm";
	}

	if (path.includes("/yarn/global/") ||
		(process.platform === "win32" && path.includes("/yarn/data/global/node_modules/"))) {
		return "yarn";
	}

	return undefined;
}

/** 本体に、導入元の道具と、同じ版のソースのパッケージを伝える。 */
function environment(binary) {
	const tool = globalInstaller(fileURLToPath(import.meta.url));
	const base = { ...process.env };

	// 再照会を止める印は起動役で消費し、アプリやその子には渡さない。
	delete base.RUVO_CLI_RESTARTED;

	if (tool) {
		base.RUVO_CLI_INSTALLER = tool;
	}

	// yarn の PnP が足す読み込みは、CLI が起動するアプリ側の Node.js には使わない。
	if (base.NODE_OPTIONS?.includes(".pnp.")) {
		base.NODE_OPTIONS = base.NODE_OPTIONS.replace(/(--require|-r|--experimental-loader)[ =]("[^"]*\.pnp\.[^"]*"|\S*\.pnp\.\S*)/g, "").trim();
	}

	if (process.env.RUVO_SOURCE || binary !== packagedBinary()) {
		return base;
	}

	try {
		const manifest = createRequire(import.meta.url).resolve("@ruvodev/source/package.json");

		return { ...base, RUVO_SOURCE: dirname(manifest) };
	} catch {
		return base;
	}
}

/**
 * クローンから入れた開発版の本体。`scripts/install.ts` などが残す番号があり、版に `(dev` が
 * 付くものに限る。
 */
function developmentBinary() {
	const home = process.env.RUVO_HOME || join(homedir(), ".ruvo");

	if (!existsSync(join(home, "dev-build"))) {
		return undefined;
	}

	const name = process.platform === "win32" ? "ruvo.exe" : "ruvo";
	const root = process.env.CARGO_INSTALL_ROOT || process.env.CARGO_HOME || join(homedir(), ".cargo");
	const path = join(root, "bin", name);

	if (!isNative(path)) {
		return undefined;
	}

	const result = spawnSync(path, ["version"], { encoding: "utf8", env: { ...process.env, RUVO_NO_UPDATE: "1", RUVO_NO_CONSOLIDATE: "1" } });

	return result.status === 0 && result.stdout.includes("(dev") ? path : undefined;
}

/** `RUVO_BIN`、開発版、npm で入れた本体、PATH の順で探す。 */
function findBinary() {
	if (process.env.RUVO_BIN) {
		return process.env.RUVO_BIN;
	}

	if (development) {
		return development;
	}

	const packaged = packagedBinary();

	if (packaged) {
		return packaged;
	}

	const name = process.platform === "win32" ? "ruvo.exe" : "ruvo";

	return (process.env.PATH ?? "")
		.split(delimiter)
		.filter(Boolean)
		.map((directory) => join(directory, name))
		.find(isNative);
}

/** 本体が見つからないときの案内。 */
function explain() {
	console.error(
		[
			japanese() ? "Ruvo の CLI 本体が見つかりません。" : "The Ruvo CLI binary was not found.",
			japanese() ? "Ruvo のソースで `cargo install --locked --path crates/ruvo-cli` を実行するか、" : "Run `cargo install --locked --path crates/ruvo-cli` in the Ruvo source,",
			japanese() ? "RUVO_BIN に本体の場所を指定してください。" : "or set RUVO_BIN to the location of the binary.",
		].join("\n"),
	);
}

/** 実行の前に新しい版を調べるコマンド。 */
const UPDATING = ["dev", "build", "check", "lint", "test", "setup", "update"];

/** 本体のグローバル引数に合わせてコマンドを読む。ヘルプと版の表示は更新しない。 */
function updateCommand(args) {
	if (args.some((arg) => arg === "--help" || arg === "--version" || /^-[y]*[hV]/.test(arg))) {
		return undefined;
	}

	for (let index = 0; index < args.length; index++) {
		const arg = args[index];

		if (arg === "--source" || arg === "--package-manager") {
			index++;
			continue;
		}

		if (arg === "-y" || arg === "--yes" || /^--(source|package-manager)=/.test(arg)) {
			continue;
		}

		// 未知のオプションや構文エラーは、更新前に本体の引数検査へ任せる。
		return arg.startsWith("-") ? undefined : arg;
	}

	return undefined;
}

/** CLI の表示言語が日本語かを調べる。指定、保存した選択、端末の言語の順。 */
function japanese() {
	let language = process.env.RUVO_LANG;

	if (!language) {
		try {
			const home = process.env.RUVO_HOME || join(homedir(), ".ruvo");

			language = readFileSync(join(home, "language"), "utf8").trim();
		} catch {
			language = undefined;
		}
	}

	if (!language || language === "auto") {
		language = process.env.LC_ALL || process.env.LANG || Intl.DateTimeFormat().resolvedOptions().locale;
	}

	return language.startsWith("ja");
}

/** `x.y.z` の版が新しいかを調べる。 */
function newer(latest, current) {
	const [a, b] = [latest, current].map((version) => version.split(".").map(Number));

	for (let index = 0; index < 3; index += 1) {
		if (a[index] !== b[index]) {
			return a[index] > b[index];
		}
	}

	return false;
}

/** npm の公開先にある最新の版。オフラインや遅い回線では待たずに諦める。 */
async function latestVersion() {
	const registry = (process.env.npm_config_registry || "https://registry.npmjs.org/").replace(/\/?$/, "/");

	try {
		const response = await fetch(`${registry}@ruvodev%2fcli/latest`, { signal: AbortSignal.timeout(1500) });

		if (!response.ok) {
			return undefined;
		}

		const { version } = await response.json();

		return typeof version === "string" && /^\d+\.\d+\.\d+$/.test(version) ? version : undefined;
	} catch {
		return undefined;
	}
}

// Windows の npm などは .cmd なのでシェルを通す。引数は固定の文字列と、数字と点だけの版。
const shell = process.platform === "win32";

/** この起動役を管理しているプロジェクトかグローバルの導入方法を返す。 */
function installer(args, current, latest) {
	let self;

	try {
		self = physicalPath(fileURLToPath(import.meta.url));
	} catch {
		return undefined;
	}

	const local = localInstaller(args, self, current, latest);

	if (local === null) {
		return undefined;
	}

	if (local) {
		// 宣言を先に書き換えた利用者の、未導入の新しい版を引き下げない。
		const requested = local.spec.replace(/^[~^]/, "");

		return /^\d/.test(requested) && newer(requested, latest) ? undefined : local;
	}

	const command = globalInstaller(self);

	if (command) {
		return { command, add: command === "yarn" ? ["global", "add"] : ["add", "-g"] };
	}

	const npm = shell ? "npm.cmd" : "npm";
	const result = spawnSync(npm, ["root", "-g"], { encoding: "utf8", shell });

	try {
		if (result.status === 0 && self.startsWith(physicalPath(result.stdout.trim()) + sep)) {
			return { command: "npm", add: ["install", "-g", "--fetch-retries=0"] };
		}
	} catch {
		// グローバルの置き場所がまだない。
	}

	return undefined;
}

/** CLI を更新し、成功したら更新後の起動役のパスを返す。失敗時は手元の版を使う。 */
function install(tool, version, quiet = false) {
	if (!quiet) {
		console.error(japanese() ? `ruvo を ${version} に更新しています (${tool.command})` : `Updating ruvo to ${version} with ${tool.command}`);
	}

	// bun は .exe、ほかは Windows では .cmd。
	const command = shell && tool.command !== "bun" ? `${tool.command}.cmd` : tool.command;
	const stdio = quiet ? ["ignore", "pipe", "pipe"] : ["ignore", 2, 2];
	const env = tool.cwd ? {
		...process.env, npm_config_global: "false", npm_config_ignore_scripts: "true",
		YARN_ENABLE_SCRIPTS: "false", RUVO_CLI_RESTARTED: "1",
	} : process.env;
	const target = tool.target ?? `@ruvodev/cli@${version}`;
	// cmd.exe が版の範囲の ^ をエスケープ文字として消費しないようにする。
	const spec = shell && target.includes("^") ? `"${target}"` : target;
	const result = spawnSync(command, [...tool.add, spec], {
		cwd: tool.cwd, stdio, shell, env,
	});

	if (result.status === 0) {
		// pnpm などで更新前の実体が消えても、アプリから張り直されたリンクを使う。
		const script = tool.cwd ? localLauncher(tool.cwd, version) : fileURLToPath(import.meta.url);

		if (script) {
			return script;
		}
	}

	if (quiet) {
		process.stderr.write(`${result.stdout ?? ""}${result.stderr ?? ""}`);
	}

	const manual = `${tool.command} ${tool.add.join(" ")} ${spec}`;

	console.error(
		japanese()
			? `更新できませんでした。手動で更新するには ${manual}`
			: `Could not update. To update manually: ${manual}`,
	);
	return false;
}

/** PATH に別の `ruvo` があれば、新しい本体に1つにまとめてもらう。 */
function consolidate() {
	spawnSync(process.execPath, [fileURLToPath(import.meta.url), "consolidate"], {
		stdio: "inherit",
		env: { ...process.env, RUVO_NO_UPDATE: "1" },
	});
}

/** `ruvo upgrade`。本体を起動する前に行うので、実行中のファイルは置き換えない。 */
async function upgrade(args) {
	const current = createRequire(import.meta.url)("../package.json").version;
	const latest = await latestVersion();

	if (!latest) {
		console.error(japanese() ? "最新の版を確認できません。通信を確認してください。" : "Cannot check the latest version. Check your network.");
		return 1;
	}

	if (!newer(latest, current)) {
		console.error(japanese() ? `ruvo ${current} は最新です` : `ruvo ${current} is up to date`);
		return 0;
	}

	const tool = installer(args, current, latest);

	if (!tool) {
		console.error(
			japanese()
				? "グローバルに入れた ruvo ではありません。プロジェクトの依存にある @ruvodev/cli を更新してください。"
				: "This ruvo is not installed globally. Update @ruvodev/cli in your project.",
		);
		return 1;
	}

	if (!install(tool, latest)) {
		return 1;
	}

	// ローカルの依存を更新しても、PATH 上の別の CLI は整理しない。
	if (!tool.cwd) {
		consolidate();
	}
	return 0;
}

/**
 * npm に新しい CLI があれば入れ、新しい起動役のパスを返す。
 * 本体を起動する前に行うので、実行中のファイルは置き換えない。
 */
async function update(args, command) {
	const skip =
		!UPDATING.includes(command) ||
		args.includes("--json") ||
		args.includes("--frozen") ||
		["CI", "RUVO_NO_UPDATE", "RUVO_NO_INSTALL", "RUVO_BIN", "RUVO_SOURCE", "RUVO_CLI_RESTARTED"].some((name) => process.env[name] !== undefined) ||
		!packagedBinary();

	if (skip) {
		return false;
	}

	const current = createRequire(import.meta.url)("../package.json").version;
	const latest = await latestVersion();

	if (!latest || !newer(latest, current)) {
		return false;
	}

	const tool = installer(args, current, latest);

	if (!tool) {
		console.error(
			japanese()
				? `ruvo ${latest} が公開されています。プロジェクトの @ruvodev/cli を更新してください。`
				: `ruvo ${latest} is available. Update @ruvodev/cli in your project.`,
		);
		return false;
	}

	// `ruvo update` は、版が変わったものだけを表示する。
	const quiet = command === "update";
	const installed = install(tool, latest, quiet);

	if (installed && quiet) {
		console.log(`ruvo CLI ${current} → ${latest}`);
	}

	return installed;
}

const args = process.argv.slice(2);
const command = updateCommand(args);
// 開発版があれば、npm の版より常に優先し、npm の版への更新もしない。
const development = process.env.RUVO_BIN ? undefined : developmentBinary();

// npm などで入れた本体の更新は、本体を起動せずにここで行う。
if (command === "upgrade" && !development && packagedBinary()) {
	process.exit(await upgrade(args));
}

const updated = development ? false : await update(args, command);
const binary = updated ? undefined : findBinary();

if (!updated && !binary) {
	explain();
	process.exit(1);
}

// 更新した後は、新しい版の起動役から起動し直す。
const child = updated
	? spawn(process.execPath, [updated, ...args], {
			stdio: "inherit",
			env: { ...process.env, RUVO_CLI_RESTARTED: "1" },
		})
	: spawn(binary, args, { stdio: "inherit", env: environment(binary) });

// Ctrl+C は子にも届くので、親は子の終了を待つ。
process.on("SIGINT", () => {});
process.on("SIGTERM", () => child.kill("SIGTERM"));

child.on("error", () => {
	explain();
	process.exit(1);
});

child.on("exit", (code) => {
	process.exit(code ?? 1);
});
