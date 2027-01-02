// プロジェクト自身が通常版の CLI を直接使っている場合だけ、同じ場所で更新する。
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join, resolve, sep } from "node:path";

const CLI = "@ruvodev/cli";
const MANAGERS = ["npm", "bun", "pnpm", "yarn"];
const LOCKS = [
	["bun.lock", "bun"], ["bun.lockb", "bun"], ["pnpm-lock.yaml", "pnpm"],
	["yarn.lock", "yarn"], ["package-lock.json", "npm"], ["npm-shrinkwrap.json", "npm"],
];

// Windows ではドライブ名の大小文字やジャンクションを OS が返す実体の表記にそろえる。
export const physicalPath = process.platform === "win32" ? realpathSync.native : realpathSync;

/** --root dir と --root=dir の両方を読む。重複や値のない指定では更新しない。 */
function option(args, name) {
	let value;

	for (let index = 0; index < args.length; index++) {
		const arg = args[index];

		if (arg !== name && !arg.startsWith(name + "=")) {
			continue;
		}

		if (value !== undefined) {
			return null;
		}

		value = arg === name ? args[++index] : arg.slice(name.length + 1);

		if (!value || value.startsWith("-")) {
			return null;
		}
	}

	return value;
}

/** 導入元や packageManager に付いた版を外し、起動してよい道具の名前だけを返す。 */
function known(text) {
	const name = typeof text === "string" && text.split(/[@/]/, 1)[0];

	return MANAGERS.find((manager) => manager === name);
}

/** 本体と同じ順で、明示した道具、プロジェクトの指定、ロックファイル、起動元を確認する。 */
function manager(args, root, manifest) {
	const requested = option(args, "--package-manager");

	if (requested !== undefined) {
		return MANAGERS.find((name) => name === requested);
	}

	if (process.env.RUVO_PACKAGE_MANAGER) {
		return known(process.env.RUVO_PACKAGE_MANAGER);
	}

	for (let folder = root; ; folder = dirname(folder)) {
		const path = join(folder, "package.json");
		const data = folder === root ? manifest
			: existsSync(path) ? JSON.parse(readFileSync(path, "utf8")) : {};

		if (data.packageManager !== undefined) {
			return known(data.packageManager);
		}

		const lock = LOCKS.find(([file]) => existsSync(join(folder, file)));

		if (lock) {
			return lock[1];
		}

		if (folder === dirname(folder)) {
			break;
		}
	}

	return known(process.env.npm_config_user_agent) ?? known(process.env.RUVO_CLI_INSTALLER) ?? "npm";
}

/** プロジェクトの外や別パッケージへのリンクはたどらない。pnpm の版ごとの置き場所は許す。 */
export function localLauncher(root, version) {
	try {
		const modules = join(root, "node_modules");
		const script = physicalPath(join(modules, CLI, "bin/ruvo.mjs"));

		if (!script.startsWith(modules + sep) || !script.endsWith(sep + join(CLI, "bin/ruvo.mjs"))) {
			return undefined;
		}

		const file = join(dirname(script), "../package.json");
		const installed = JSON.parse(readFileSync(file, "utf8"));

		return installed.name === CLI && installed.version === version ? script : undefined;
	} catch {
		return undefined;
	}
}

/** 依存の種類を変えず、更新するパッケージを CLI だけに絞る。 */
function argumentsFor(command, dev, spec, latest) {
	const npm = command === "npm";
	const long = npm || command === "pnpm";
	const flags = npm ? ["--global=false", "--fetch-retries=0", "--no-audit", "--no-fund"] : [];

	if (command !== "yarn") {
		flags.push("--ignore-scripts");
	}

	// latest と * は、宣言を固定の版にせずロックファイルと本体だけ更新する。
	if ((spec === "latest" || spec === "*") && command !== "yarn") {
		if (command === "pnpm") {
			flags.push("--no-save");
		}

		return { add: ["update", ...flags], target: CLI };
	}

	if (dev) {
		flags.push(long ? "--save-dev" : "--dev");
	} else if (long) {
		flags.push("--save-prod");
	}

	if (/^\d/.test(spec)) {
		flags.push(long ? "--save-exact" : "--exact");
	} else if (spec.startsWith("~") && npm) {
		flags.push("--save-prefix=~");
	}

	const range = !npm && /^[~^]/.test(spec) ? spec[0] : "";

	return { add: [npm ? "install" : "add", ...flags], target: `${CLI}@${range}${latest}` };
}

/** ローカルではなければ undefined、ローカルだが変更してはいけなければ null。 */
export function localInstaller(args, self, current, latest) {
	const folder = option(args, "--root");
	let cwd;

	if (folder === null || !/^\d+\.\d+\.\d+$/.test(current)) {
		return undefined;
	}

	try {
		cwd = physicalPath(resolve(folder ?? "."));

		if (physicalPath(join(cwd, "node_modules", CLI, "bin/ruvo.mjs")) !== self) {
			return undefined;
		}
	} catch {
		return undefined;
	}

	// npm link でグローバルの起動役を指していても、グローバルの更新には進めない。
	try {
		const file = join(cwd, "package.json");

		if (localLauncher(cwd, current) !== self || physicalPath(file) !== file) {
			return null;
		}

		const manifest = JSON.parse(readFileSync(file, "utf8"));
		const dep = manifest.dependencies?.[CLI];
		const dev = manifest.devDependencies?.[CLI];
		const spec = dep ?? dev;

		// 競合した指定、試験版、workspace/file/link、別名やリポジトリ指定は管理しない。
		if ((dep !== undefined && dev !== undefined)
			|| manifest.optionalDependencies?.[CLI] !== undefined
			|| manifest.peerDependencies?.[CLI] !== undefined
			|| manifest.overrides?.[CLI] !== undefined
			|| manifest.resolutions?.[CLI] !== undefined
			|| manifest.pnpm?.overrides?.[CLI] !== undefined
			|| typeof spec !== "string" || !/^(?:[~^]?\d+\.\d+\.\d+|latest|\*)$/.test(spec)) {
			return null;
		}

		const command = manager(args, cwd, manifest);

		if (command) {
			return { command, cwd, spec, ...argumentsFor(command, dev !== undefined, spec, latest) };
		}
	} catch {
		// 読めないファイルや不正な JSON は、そのまま本体の検査に任せる。
	}

	return null;
}
