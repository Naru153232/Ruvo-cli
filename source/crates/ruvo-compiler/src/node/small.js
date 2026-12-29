// 値が少ない Node.js のモジュールをまとめて用意する。名前ごとのモジュールが、ここから取り出す。
"use strict";
const EventEmitter = require("ruvo-node:events");

/** 非同期の処理をまたいだ値の引き継ぎはできず、`run` の中の同期の処理にだけ見せる。 */
class AsyncLocalStorage {
	#value;

	run(value, work, ...args) {
		const before = this.#value;

		this.#value = value;

		try {
			return work(...args);
		} finally {
			this.#value = before;
		}
	}

	exit(work, ...args) {
		return this.run(undefined, work, ...args);
	}

	getStore() {
		return this.#value;
	}

	enterWith(value) {
		this.#value = value;
	}

	disable() {
		this.#value = undefined;
	}
}

class AsyncResource {
	runInAsyncScope(work, self, ...args) {
		return work.apply(self, args);
	}

	emitDestroy() {
		return this;
	}

	static bind(work) {
		return work;
	}
}

/** 受け取り手のいない記録用の口。 */
const channel = (name) => ({
	name, hasSubscribers: false, publish() {}, subscribe() {}, unsubscribe() {},
	runStores: (_, work, self, ...args) => work.apply(self, args),
});

exports.async_hooks = {
	AsyncLocalStorage, AsyncResource,
	createHook: () => ({ enable() {}, disable() {} }),
	executionAsyncId: () => 0,
	triggerAsyncId: () => 0,
};
exports.diagnostics_channel = {
	channel, hasSubscribers: () => false, subscribe() {}, unsubscribe() {},
	tracingChannel: (name) => ({
		hasSubscribers: false,
		start: channel(name), end: channel(name), asyncStart: channel(name), asyncEnd: channel(name), error: channel(name),
		traceSync: (work, _, self, ...args) => work.apply(self, args),
		tracePromise: (work, _, self, ...args) => work.apply(self, args),
		traceCallback: (work, _, __, self, ...args) => work.apply(self, args),
	}),
};
exports.os = {
	EOL: "\n", arch: () => "", constants: { signals: {} }, cpus: () => [], endianness: () => "LE",
	freemem: () => 0, homedir: () => "/", hostname: () => "", loadavg: () => [0, 0, 0],
	networkInterfaces: () => ({}), platform: () => "browser", release: () => "", tmpdir: () => "/tmp",
	totalmem: () => 0, type: () => "Browser", uptime: () => 0, userInfo: () => ({ username: "", homedir: "/" }),
	version: () => "",
};
exports.perf_hooks = {
	performance: globalThis.performance, constants: {},
	PerformanceObserver: class {
		observe() {}
		disconnect() {}
	},
	monitorEventLoopDelay: () => ({ enable() {}, disable() {} }),
};
exports.tty = { isatty: () => false, ReadStream: EventEmitter, WriteStream: EventEmitter };
exports.worker_threads = { isMainThread: true, parentPort: null, workerData: null, threadId: 0 };

/** 予約の番号の代わりに、`unref` を持つ値を返す。 */
class Timer {
	constructor(id) {
		this.id = id;
	}

	ref() {
		return this;
	}

	unref() {
		return this;
	}

	hasRef() {
		return true;
	}

	[Symbol.toPrimitive]() {
		return this.id;
	}
}

const clear = (stop) => (timer) => stop(timer instanceof Timer ? timer.id : timer);

exports.timers = {
	setTimeout: (...args) => new Timer(setTimeout(...args)),
	setInterval: (...args) => new Timer(setInterval(...args)),
	setImmediate: (work, ...args) => new Timer(setTimeout(work, 0, ...args)),
	clearTimeout: clear((id) => clearTimeout(id)),
	clearInterval: clear((id) => clearInterval(id)),
	clearImmediate: clear((id) => clearTimeout(id)),
	promises: {
		setTimeout: (delay, value) => new Promise((resolve) => { setTimeout(resolve, delay, value); }),
		setImmediate: (value) => new Promise((resolve) => { setTimeout(resolve, 0, value); }),
		scheduler: { wait: (delay) => new Promise((resolve) => { setTimeout(resolve, delay); }) },
	},
};
