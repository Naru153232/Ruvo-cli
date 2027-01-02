/**
 * アプリのJSを動かすための共通の土台。Engineの起動時に1回だけ評価する。
 *
 * 主な機能
 * - モジュールの読み込みと公開値の解決
 * - `globalThis.__ruvo`(SDKが使う画面の操作)
 * - タイマー、console、エラーの位置の読み取り
 *
 * EngineとJSのやり取りは、どのJSエンジンでも使えるように文字列だけで行う。JSが残した結果は
 * ためておき、Engineが `drain` でまとめて受け取る。
 */
// 表示する文。Rust が端末の言語の表を `__ruvoMessages` に入れる。
globalThis.__ruvoMessage = (id, ...values) => {
	let index = 0;

	return (globalThis.__ruvoMessages?.[id] ?? id).replace(/\{\}/g, () => String(values[index++] ?? ""));
};

function installRuvoRuntime(provideModules) {
	const global = globalThis;

	if (global.__ruvoHost) {
		return;
	}

	/** 1件の記録の長さと、Engineが受け取るまでにためる件数の上限。 */
	const MAX_LOG_LENGTH = 8000;
	const MAX_LOGS = 1000;
	/** 例外に付ける呼び出しの数の上限。 */
	const MAX_FRAMES = 10;
	const isBrowser = typeof document !== "undefined" || typeof WorkerGlobalScope !== "undefined";

	/** Engineにまだ渡していない結果。 */
	let output = { ops: [], logs: [], errors: [] };
	/** 大きい変更を渡すときの1回分の件数と、残りの変更。 */
	const BATCH = 4096;
	let pending = [];
	/** Engineから呼ばれている最中か。 */
	let depth = 0;
	/** Engineが知らせた時刻と、そのときの `Date.now()`。 */
	let time = 0;
	let timeSetAt = Date.now();

	/** Engineの外で結果ができたら、受け取りに来るよう頼む。 */
	function notify() {
		if (depth === 0) {
			global.__ruvoWake?.();
		}
	}

	/** Engineの時刻を覚える。 */
	function setTime(now) {
		time = now;
		timeSetAt = Date.now();
	}

	/** Engineの時計での現在の時刻を返す。 */
	function currentTime() {
		return time + Math.max(0, Date.now() - timeSetAt);
	}

	/** `work` を実行し、例外を記録する。最後まで動いたかを返す。 */
	function guard(work) {
		depth++;

		try {
			work();
			return true;
		} catch (error) {
			output.errors.push(describe(error));
			return false;
		} finally {
			depth--;

			if (output.errors.length) {
				notify();
			}
		}
	}

	// ---- モジュール ----

	/** 読み込み済みのモジュール。`exports` が `null` なら、まだ評価していない。 */
	const modules = new Map();

	/** 循環参照は準備中の公開値を共有し、評価失敗後は同じ例外を返す。 */
	function load(id) {
		const record = modules.get(id);

		if (!record) {
			throw new Error(__ruvoMessage("js.module_not_found", id));
		}

		if ("error" in record) {
			throw record.error;
		}

		if (record.exports) {
			return record.exports;
		}

		/** 開発中の差し替えでは、実行した依存だけをたどる。 */
		function requireModule(next) {
			record.deps?.add(next);
			return load(next);
		}

		/** 呼び出し元の処理が終わってから、同じ世代に属する同梱モジュールを評価する。 */
		function loadLater(next) {
			return Promise.resolve().then(() => {
				if (modules.get(id) !== record || "error" in record) {
					throw new Error(__ruvoMessage("js.invalid_importer", id));
				}

				return requireModule(next);
			});
		}

		const exports = (record.exports = Object.create(null));
		/** 他のモジュールが公開した値の更新もそのまま参照する。 */
		const define = (name, get) =>
			Object.defineProperty(exports, name, { enumerable: true, configurable: true, get });

		try {
			record.run.call(
				undefined,
				requireModule,
				(getters) => Object.entries(getters).forEach(([name, get]) => define(name, get)),
				(other) => {
					for (const name of Object.keys(other)) {
						if (name !== "default" && !(name in exports)) {
							define(name, () => other[name]);
						}
					}
				},
				loadLater,
			);
		} catch (error) {
			record.error = error;
			record.exports = null;
			throw error;
		}

		return exports;
	}

	// ---- エラー ----

	/** スタックの1行から、ファイルと位置を読む。V8とQuickJSは `at`、JavaScriptCoreは `@` で書く。 */
	const FRAME = /^\s*(?:at (?:(.*?) \()?|([^@]*)@)?(.+?):(\d+)(?::(\d+))?\)?$/;
	/** JSエンジンが、名前のない関数やファイルの直下に付ける名前。 */
	const UNNAMED = /^$|<|^(?:anonymous|eval|eval code|global code)$/;

	/** 例外を、Engineに渡す形にする。位置と呼び出しは、できるだけアプリのファイルだけを指す。 */
	function describe(error) {
		const isError = error !== null && typeof error === "object" && "message" in error;
		const message = isError ? `${error.name ?? "Error"}: ${error.message}` : String(error);
		// 評価したコードの位置をスタックに出さないブラウザでは、ホストが補ったものを使う。
		const stack = isError ? (global.__ruvoStack?.(error) ?? error.stack) : "";
		const frames = String(stack || "")
			.split("\n")
			.map((line) => FRAME.exec(line))
			.filter((match) => match && modules.has(match[3]))
			.map(([, called, owner, module, line, column]) => ({
				function: UNNAMED.test(called ?? owner ?? "") ? null : (called ?? owner),
				module,
				line: Number(line),
				column: column ? Number(column) : null,
			}));
		const own = frames.filter((frame) => !/^ruvo(\/|$)/.test(frame.module));
		const calls = own.length ? own : frames;

		// 1つだけなら位置と同じなので、一覧にしない。
		return { message, ...calls[0], stack: calls.length > 1 ? calls.slice(0, MAX_FRAMES) : [] };
	}

	// ---- console ----

	/** 記録用に値を文字列にする。 */
	function format(value) {
		if (typeof value === "string") {
			return value;
		}

		if (value instanceof Error) {
			return describe(value).message;
		}

		if (typeof value === "object" && value !== null) {
			try {
				return JSON.stringify(value) ?? String(value);
			} catch {
				return Object.prototype.toString.call(value);
			}
		}

		return String(value);
	}

	/** 記録を1件ためる。長すぎるものは切り、受け取られないまま増えたものは捨てる。 */
	function addLog(level, values) {
		const count = output.logs.length;

		if (count > MAX_LOGS) {
			return;
		}

		if (count === MAX_LOGS) {
			output.logs.push(["warn", __ruvoMessage("js.logs_dropped")]);
			return;
		}

		let text = values.map(format).join(" ");

		if (text.length > MAX_LOG_LENGTH) {
			// 文字の途中で切ると、Engineが読めない文字列になる。
			const head = text.slice(0, MAX_LOG_LENGTH).replace(/[\uD800-\uDBFF]$/, "");

			text = __ruvoMessage("js.log_truncated", head, text.length - head.length);
		}

		output.logs.push([level, text]);
		notify();
	}

	if (!isBrowser) {
		const log = (level) => (...values) => addLog(level, values);

		global.console = {
			debug: log("debug"),
			log: log("info"),
			info: log("info"),
			warn: log("warn"),
			error: log("error"),
		};
		installConsoleExtras(global.console);
	}

	/** npm のパッケージが呼ぶことのある、残りの記録の関数を足す。 */
	function installConsoleExtras(console) {
		const counts = new Map();
		const starts = new Map();
		const elapsed = (label) => `${label}: ${Date.now() - (starts.get(label) ?? Date.now())}ms`;

		Object.assign(console, {
			trace: console.debug,
			dir: (value) => console.log(value),
			dirxml: console.log,
			table: (value) => console.log(value),
			group: console.log,
			groupCollapsed: console.log,
			groupEnd() {},
			assert(passed, ...values) {
				if (!passed) {
					console.error("Assertion failed:", ...values);
				}
			},
			count(label = "default") {
				counts.set(label, (counts.get(label) ?? 0) + 1);
				console.log(`${label}: ${counts.get(label)}`);
			},
			countReset: (label = "default") => void counts.delete(label),
			time: (label = "default") => void starts.set(label, Date.now()),
			timeLog: (label = "default", ...values) => console.log(elapsed(label), ...values),
			timeEnd(label = "default") {
				console.log(elapsed(label));
				starts.delete(label);
			},
		});
	}

	// ---- 乱数 ----

	/** OS の乱数から作った、次の計算に使う鍵。 */
	let seed = null;

	/** ChaCha20 の一区切り、64 バイトを作る。 */
	function chacha(key, counter) {
		const start = Uint32Array.of(
			0x61707865, 0x3320646e, 0x79622d32, 0x6b206574, ...key, counter, 0, 0, 0,
		);
		const state = start.slice();
		const mix = (a, b, turn) => {
			const value = state[a] ^ state[b];

			state[a] = (value << turn) | (value >>> (32 - turn));
		};
		const quarter = (a, b, c, d) => {
			state[a] += state[b];
			mix(d, a, 16);
			state[c] += state[d];
			mix(b, c, 12);
			state[a] += state[b];
			mix(d, a, 8);
			state[c] += state[d];
			mix(b, c, 7);
		};

		for (let round = 0; round < 10; round++) {
			quarter(0, 4, 8, 12);
			quarter(1, 5, 9, 13);
			quarter(2, 6, 10, 14);
			quarter(3, 7, 11, 15);
			quarter(0, 5, 10, 15);
			quarter(1, 6, 11, 12);
			quarter(2, 7, 8, 13);
			quarter(3, 4, 9, 14);
		}

		return state.map((value, index) => value + start[index]);
	}

	/** 推測できないバイト列を作る。鍵は毎回作り直し、前の結果をたどれないようにする。 */
	function random(count) {
		if (!seed) {
			throw new Error("Random values are not available");
		}

		const key = seed;
		const bytes = new Uint8Array(count);

		seed = chacha(key, 0).slice(0, 8);

		for (let at = 0, counter = 1; at < count; at += 64, counter++) {
			const block = new Uint8Array(chacha(key, counter).buffer);

			bytes.set(block.subarray(0, count - at), at);
		}

		return bytes;
	}

	// ---- タイマー ----

	/** 番号ごとのタイマー。 */
	const timers = new Map();
	let frameCallbacks = new Map();
	let nextTimer = 1;

	/** タイマーを加えて番号を返す。 */
	function addTimer(callback, delay, interval, values) {
		const wait = Math.max(interval ? 4 : 0, Number(delay) || 0);
		const id = nextTimer++;

		timers.set(id, { at: currentTime() + wait, callback, values, every: interval ? wait : null });
		return id;
	}

	/** 時刻になったタイマーを、早い順に呼ぶ。途中で加わったものは次の回に回す。 */
	function runTimers() {
		const due = [...timers].filter(([, timer]) => timer.at <= time);

		due.sort(([, a], [, b]) => a.at - b.at);

		for (const [id, timer] of due) {
			if (!timers.has(id)) {
				continue;
			}

			// 遅れた分をまとめて呼ばないように、次の時刻は今から数える。
			if (timer.every === null) {
				timers.delete(id);
			} else {
				timer.at = time + timer.every;
			}

			guard(() => timer.callback(...timer.values));
		}
	}

	const remove = (id) => void timers.delete(id);

	global.setTimeout ??= (callback, delay, ...values) => addTimer(callback, delay, false, values);
	global.setInterval ??= (callback, delay, ...values) => addTimer(callback, delay, true, values);
	global.clearTimeout ??= remove;
	global.clearInterval ??= remove;
	/** ホストが次の配置を始める直前に実行する。 */
	function beforeLayout(callback) {
		frameCallbacks.set(nextTimer, callback);
		return nextTimer++;
	}

	global.requestAnimationFrame ??= beforeLayout;
	global.cancelAnimationFrame ??= (id) => void frameCallbacks.delete(id);
	global.queueMicrotask ??= (callback) => void Promise.resolve().then(() => guard(callback));
	global.performance ??= { now: currentTime };

	// ---- SDKとEngineのつなぎ ----

	let handler = null;
	// アプリを読み込む前に届いたリンクと通知の押下。開発ホストは起動の後で読み込む。
	let early = [];

	global.__ruvo = {
		viewport: undefined,
		/** 指定した数の乱数のバイト列を返す。ブラウザでは自身の `crypto` を使う。 */
		random,
		/** 描画コールバックと時間の原点を合わせる。QuickJS 自身の時計とは起点が異なる。 */
		frameTime: isBrowser ? () => global.performance.now() : currentTime,
		/** Web でも指の通知と混ざらないよう、Engine が描くフレームの先頭で動かす。 */
		beforeFrame(callback) {
			// 同じフレームの先行処理からの取り消しも、キューを取り出した後まで受け付ける。
			let active = true;
			const id = beforeLayout((now) => {
				if (active) {
					callback(now);
				}
			});

			notify();
			return () => {
				active = false;
				frameCallbacks.delete(id);
			};
		},
		/** 画面の変更を、書かれた順にためる。 */
		commit(ops) {
			for (const op of ops) {
				output.ops.push(op);
			}

			notify();
		},
		/** イベントを受け取る関数を登録する。 */
		onEvent(next) {
			handler = next;

			for (const [type, payload] of early.splice(0)) {
				guard(() => handler?.(0, type, payload));
			}
		},
	};

	/** Engineが呼ぶ関数。引数と戻り値は文字列。 */
	global.__ruvoHost = {
		...provideModules(modules, load, guard, isBrowser ? addLog : null),
		/** 共通の JS が出す文を、端末の言語で受け取る。 */
		messages(json) {
			global.__ruvoMessages = JSON.parse(json);
			return "";
		},
		/** 起動時に、OS の乱数 32 バイトを 8 個の整数で受け取る。 */
		entropy(json) {
			seed = Uint32Array.from(JSON.parse(json));
			return "";
		},
		/**
		 * イベントを配り、アプリが処理したら `"true"` を返す。
		 * 長押しとメニューは、処理を止めなくてもハンドラーが動いたら `"heard"` を返す。
		 */
		event(json) {
			const { now, id, type, payload } = JSON.parse(json);

			setTime(now);

			// ホストの能力と端末操作の完了通知は画面のイベントとして伝播させない。
			if (id === 0 && type === "hostInfo") {
				global.__ruvo.hostInfo = Object.freeze(payload);
				return "true";
			}

			if (id === 0 && type === "deviceResult") {
				guard(() => global.__ruvo.deviceResult?.(payload));
				return "true";
			}

			if (id === 0 && type === "mediaEvent") {
				guard(() => global.__ruvo.mediaEvent?.(payload));
				return "true";
			}

			if (id === 0 && type === "viewport") {
				global.__ruvo.viewport = payload;
			}

			if (!handler && id === 0 && (type === "link" || type === "notification")) {
				// 古いものから捨て、ためる量を抑える。
				early = [...early.slice(-7), [type, payload]];
			}

			let response;

			guard(() => {
				response = handler?.(id, type, payload);
			});
			return response === "heard" ? response : String(response === true);
		},
		/** 時刻を進め、時刻になったタイマーを動かす。 */
		tick(now) {
			setTime(Number(now));
			runTimers();
			return "";
		},
		/** 画面を描く直前の処理を動かす。 */
		frame(now) {
			setTime(Number(now));
			const callbacks = frameCallbacks;

			frameCallbacks = new Map();

			for (const callback of callbacks.values()) {
				guard(() => callback(time));
			}

			return "";
		},
		/** 先の drain で確定させた変更を順番に渡す。 */
		drainOps() {
			return pending.pop() ?? "";
		},
		/** たまった結果を渡す。大量の変更では、全件を含む巨大な文字列を作らない。 */
		drain(mode) {
			let wake = null;

			for (const timer of timers.values()) {
				wake = Math.min(wake ?? Infinity, timer.at);
			}

			// 前の読み取りが途中で失敗していても、次の結果と混ぜない。
			pending.length = 0;
			const count = output.ops.length;
			const split = mode === "batch" && count > BATCH;
			const result = JSON.stringify({
				...output,
				ops: split ? output.ops.slice(0, BATCH) : output.ops,
				remaining: split ? count - BATCH : undefined,
				// ブラウザは自身のconsoleで表示する。
				isShown: isBrowser,
				wake,
				frame: frameCallbacks.size > 0,
			});

			// Promise の処理で次の変更が届いても、今回の中身は変わらないよう先に文字列にする。
			if (split) {
				const rest = [];

				for (let at = BATCH; at < count; at += BATCH) {
					rest.push(JSON.stringify(output.ops.slice(at, Math.min(at + BATCH, count))));
				}

				pending = rest.reverse();
			}

			output = { ops: [], logs: [], errors: [] };
			return result;
		},
	};
}
