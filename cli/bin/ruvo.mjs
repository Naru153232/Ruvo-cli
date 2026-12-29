#!/usr/bin/env node
// npm の `ruvo` コマンド。Rust で作った本体を探して、引数と入出力をそのまま渡す。
// 公開した package は node_modules に入り型を除去できないため、ここだけ JavaScript で書く。

import { spawn, spawnSync } from "node:child_process";
import { closeSync, openSync, readFileSync, readSync, realpathSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { delimiter, dirname, join, sep } from "node:path";
import { fileURLToPath } from "node:url";

/** 先頭が `#!` のファイル（この起動役や npm の代理スクリプト）を本体と取り違えないようにする。 */
function isNative(path) {
	try {
		const real = realpathSync(path);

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
function globalInstaller(path) {
	if (path.includes("/install/global/node_modules/")) {
		return "bun";
	}

	if (path.includes("/pnpm/global/")) {
		return "pnpm";
	}

	return path.includes("/yarn/global/") ? "yarn" : undefined;
}

/** 本体に、導入元の道具と、同じ版のソースのパッケージを伝える。 */
function environment(binary) {
	const tool = globalInstaller(fileURLToPath(import.meta.url).replaceAll("\\", "/"));
	const base = { ...process.env };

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

/** `RUVO_BIN`、npm で入れた本体、PATH の順で探す。 */
function findBinary() {
	if (process.env.RUVO_BIN) {
		return process.env.RUVO_BIN;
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
const UPDATING = ["dev", "build", "check", "lint", "test", "setup"];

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
		const { version } = await response.json();

		return /^\d+\.\d+\.\d+$/.test(version) ? version : undefined;
	} catch {
		return undefined;
	}
}

// Windows の npm などは .cmd なのでシェルを通す。引数は固定の文字列と、数字と点だけの版。
const shell = process.platform === "win32";

/** この起動役を入れた道具。グローバルに入れたものでなければ undefined。 */
function installer() {
	let self;

	try {
		self = realpathSync(fileURLToPath(import.meta.url));
	} catch {
		return undefined;
	}

	const path = self.replaceAll("\\", "/");

	if (path.includes("/install/global/node_modules/")) {
		return { command: "bun", add: ["add", "-g"] };
	}

	if (path.includes("/pnpm/global/")) {
		return { command: "pnpm", add: ["add", "-g"] };
	}

	if (path.includes("/yarn/global/")) {
		return { command: "yarn", add: ["global", "add"] };
	}

	const npm = shell ? "npm.cmd" : "npm";
	const result = spawnSync(npm, ["root", "-g"], { encoding: "utf8", shell });

	try {
		if (result.status === 0 && self.startsWith(realpathSync(result.stdout.trim()) + sep)) {
			return { command: "npm", add: ["install", "-g", "--fetch-retries=0"] };
		}
	} catch {
		// グローバルの置き場所がまだない。
	}

	return undefined;
}

/** 道具を使って CLI を指定の版にする。成功したら true。 */
function install(tool, version) {
	console.error(japanese() ? `ruvo を ${version} に更新しています (${tool.command})` : `Updating ruvo to ${version} with ${tool.command}`);

	// bun は .exe、ほかは Windows では .cmd。
	const command = shell && tool.command !== "bun" ? `${tool.command}.cmd` : tool.command;
	const result = spawnSync(command, [...tool.add, `@ruvodev/cli@${version}`], { stdio: ["ignore", 2, 2], shell });

	if (result.status === 0) {
		return true;
	}

	const manual = `${tool.command} ${tool.add.join(" ")} @ruvodev/cli@${version}`;

	console.error(
		japanese()
			? `更新できませんでした。手動で更新するには ${manual}`
			: `Could not update. To update manually: ${manual}`,
	);
	return false;
}

/** PATH にある `ruvo` を、使われる順に返す。 */
function commandsOnPath() {
	const names = shell ? ["ruvo.exe", "ruvo.cmd"] : ["ruvo"];

	return (process.env.PATH ?? "")
		.split(delimiter)
		.filter(Boolean)
		.flatMap((directory) => names.map((name) => join(directory, name)))
		.filter((file) => {
			try {
				return statSync(file).isFile();
			} catch {
				return false;
			}
		});
}

/** 更新しても、PATH で先にある別の古い `ruvo` が使われる場合は知らせる。 */
function reportShadow(version) {
	const found = commandsOnPath();

	if (found.length === 0) {
		return;
	}

	const result = spawnSync(shell ? `"${found[0]}"` : found[0], ["version"], {
		encoding: "utf8",
		env: { ...process.env, RUVO_NO_UPDATE: "1" },
		shell,
	});
	const first = result.stdout?.match(/\d+\.\d+\.\d+/)?.[0];

	if (!first || first === version) {
		return;
	}

	console.error(
		[
			japanese()
				? `注意: ターミナルの ruvo は ${found[0]} (${first}) が使われ、${version} になりません。`
				: `Note: your terminal runs ${found[0]} (${first}), not ${version}.`,
			...found.map((file) => `  ${file}`),
			japanese()
				? "使わないものを削除してください。cargo で入れたものは cargo uninstall ruvo-cli、npm は npm uninstall -g @ruvodev/cli、bun は bun remove -g @ruvodev/cli です。"
				: "Remove the ones you do not use: cargo uninstall ruvo-cli, npm uninstall -g @ruvodev/cli, or bun remove -g @ruvodev/cli.",
		].join("\n"),
	);
}

/** `ruvo upgrade`。本体を起動する前に行うので、実行中のファイルは置き換えない。 */
async function upgrade() {
	const current = createRequire(import.meta.url)("../package.json").version;
	const latest = await latestVersion();

	if (!latest) {
		console.error(japanese() ? "最新の版を確認できません。通信を確認してください。" : "Cannot check the latest version. Check your network.");
		return 1;
	}

	if (newer(latest, current)) {
		const tool = installer();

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
	} else {
		console.error(japanese() ? `ruvo ${current} は最新です` : `ruvo ${current} is up to date`);
	}

	reportShadow(newer(latest, current) ? latest : current);
	return 0;
}

/**
 * npm に新しい CLI があれば入れる。入れたら true。
 * 本体を起動する前に行うので、実行中のファイルは置き換えない。
 */
async function update(args) {
	const skip =
		!UPDATING.includes(args.find((argument) => !argument.startsWith("-"))) ||
		args.includes("--json") ||
		args.includes("--frozen") ||
		["CI", "RUVO_NO_UPDATE", "RUVO_NO_INSTALL", "RUVO_BIN", "RUVO_SOURCE"].some((name) => process.env[name]) ||
		!packagedBinary();

	if (skip) {
		return false;
	}

	const current = createRequire(import.meta.url)("../package.json").version;
	const latest = await latestVersion();

	if (!latest || !newer(latest, current)) {
		return false;
	}

	const tool = installer();

	if (!tool) {
		console.error(
			japanese()
				? `ruvo ${latest} が公開されています。プロジェクトの @ruvodev/cli を更新してください。`
				: `ruvo ${latest} is available. Update @ruvodev/cli in your project.`,
		);
		return false;
	}

	return install(tool, latest);
}

const args = process.argv.slice(2);

// npm などで入れた本体の更新は、本体を起動せずにここで行う。
if (args.find((argument) => !argument.startsWith("-")) === "upgrade" && !args.some((a) => a === "--help" || a === "-h") && packagedBinary()) {
	process.exit(await upgrade());
}

const updated = await update(args);
const binary = updated ? undefined : findBinary();

if (!updated && !binary) {
	explain();
	process.exit(1);
}

// 更新した後は、新しい版の起動役から起動し直す。
const child = updated
	? spawn(process.execPath, [fileURLToPath(import.meta.url), ...args], {
			stdio: "inherit",
			env: { ...process.env, RUVO_NO_UPDATE: "1" },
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
