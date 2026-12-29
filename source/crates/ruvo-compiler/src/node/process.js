// Node.js の process のうち、npm の部品が調べる値を用意する。
"use strict";
const EventEmitter = require("ruvo-node:events");

const started = Date.now();
const elapsed = () => Date.now() - started;

/** 経過時間を秒とナノ秒で返す。 */
function hrtime(since) {
	const total = elapsed();
	let seconds = Math.floor(total / 1000);
	let nanoseconds = Math.floor((total % 1000) * 1e6);

	if (since) {
		seconds -= since[0];
		nanoseconds -= since[1];

		if (nanoseconds < 0) {
			seconds--;
			nanoseconds += 1e9;
		}
	}

	return [seconds, nanoseconds];
}

hrtime.bigint = () => BigInt(Math.floor(elapsed() * 1e6));

/** 一行ずつ記録に出す、標準出力の代わり。 */
function output(write) {
	return Object.assign(new EventEmitter(), {
		isTTY: false,
		columns: 80,
		writable: true,
		write(text) {
			write(String(text).replace(/\n$/, ""));
			return true;
		},
		end() {},
	});
}

const process = Object.assign(new EventEmitter(), {
	title: "ruvo",
	/** Node.js ではないことを、部品が判断できるようにする。 */
	browser: true,
	env: { NODE_ENV: "production" },
	argv: [],
	execArgv: [],
	execPath: "",
	pid: 1,
	platform: "browser",
	arch: "",
	version: "",
	versions: {},
	release: {},
	features: {},
	exitCode: undefined,
	stdout: output((text) => console.log(text)),
	stderr: output((text) => console.error(text)),
	stdin: Object.assign(new EventEmitter(), { isTTY: false }),
	hrtime,
	nextTick(work, ...args) {
		queueMicrotask(() => work(...args));
	},
	cwd: () => "/",
	chdir() {
		throw new Error("process.chdir is not supported");
	},
	umask: () => 0,
	uptime: () => elapsed() / 1000,
	memoryUsage: () => ({ rss: 0, heapTotal: 0, heapUsed: 0, external: 0, arrayBuffers: 0 }),
	emitWarning(warning) {
		console.warn(String(warning?.message ?? warning));
	},
	/** アプリは終了しない。部品が続きを動かさないように例外にする。 */
	exit(code) {
		throw new Error(`process.exit(${code ?? 0}) is not supported`);
	},
	binding() {
		throw new Error("process.binding is not supported");
	},
});

module.exports = process;
