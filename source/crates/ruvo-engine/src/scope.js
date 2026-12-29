/**
 * 開発時だけ、モジュールの評価ごとにタイマーと解除関数を所有する。
 * ブラウザやホストのグローバル関数は書き換えず、アプリの通常の呼び出しに範囲を限定する。
 */
function moduleScopes(guard) {
	const global = globalThis;
	let current = null;

	/** モジュール直下から登録した購読を、評価失敗時と差し替え時に解除する。 */
	global.__ruvo.onDispose = (dispose) => {
		current?.cleanups.add(dispose);
	};

	/** 宣言が消えたモジュール直下の状態だけを後で選べるようにする。 */
	global.__ruvo.useStateKey = (key) => {
		current?.keys.add(key);
	};

	/** 予約番号の範囲はタイマーとフレームとで異なるため、別々の集合で管理する。 */
	function record(factory) {
		const timers = new Set();
		const frames = new Set();
		const cleanups = new Set();
		const keys = new Set();
		let stopped = false;

		/** 1 回限りの予約は呼び出す前に外し、同じ処理からの再予約を妨げない。 */
		function schedule(collection, request, repeat, callback, args) {
			if (stopped) {
				return 0;
			}

			if (typeof callback !== "function") {
				throw new TypeError(__ruvoMessage("js.timer_function"));
			}

			const id = request.call(global, (...values) => {
				if (stopped || !collection.has(id)) {
					return;
				}

				if (!repeat) {
					collection.delete(id);
				}

				callback(...values);
			}, ...args);

			collection.add(id);
			return id;
		}

		/** setTimeout と setInterval の番号は相互に解除できる。 */
		function clearTimer(id) {
			timers.delete(id);
			global.clearTimeout(id);
		}

		const evaluate = factory({
			setTimeout: (callback, ...args) => schedule(timers, global.setTimeout, false, callback, args),
			setInterval: (callback, ...args) => schedule(timers, global.setInterval, true, callback, args),
			clearTimeout: clearTimer,
			clearInterval: clearTimer,
			requestAnimationFrame: (callback) =>
				schedule(frames, global.requestAnimationFrame, false, callback, []),
			/** 描画直前の呼び出しを止める。 */
			cancelAnimationFrame(id) {
				frames.delete(id);
				global.cancelAnimationFrame(id);
			},
		});

		/** 入れ子の import から戻ったら呼び出し元に所有権を戻す。 */
		function run(...args) {
			const parent = current;

			current = { cleanups, keys };

			try {
				return evaluate(...args);
			} catch (error) {
				// import() の失敗は同期更新の巻き戻しの後でも起こるため、ここで解除する。
				dispose();
				throw error;
			} finally {
				current = parent;
			}
		}

		/** 一つの後処理が失敗しても残りの解除を続ける。 */
		function dispose() {
			if (stopped) {
				return;
			}

			stopped = true;

			for (const id of timers) {
				global.clearTimeout(id);
			}

			for (const id of frames) {
				global.cancelAnimationFrame(id);
			}

			for (const cleanup of cleanups) {
				guard(cleanup);
			}

			timers.clear();
			frames.clear();
			cleanups.clear();
		}

		return { run, factory, dispose, keys, exports: null, deps: new Set() };
	}

	return record;
}
