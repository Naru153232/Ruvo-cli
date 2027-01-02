/**
 * 開発時だけ、モジュールの評価ごとにタイマーと解除関数を所有する。
 * ブラウザやホストのグローバル関数は書き換えず、アプリの通常の呼び出しに範囲を限定する。
 */
function moduleScopes(guard) {
	const global = globalThis;
	// 別のモジュールからも取り消せるよう、予約中の番号だけを所有者の集合に結び付ける。
	const timerOwners = new Map();
	const frameOwners = new Map();
	let current = null;
	let active = null;
	let evaluating = null;

	/** 評価中のモジュールを予約の所有者にする。予約の中で次の処理を頼んでも引き継ぐ。 */
	function runAs(owner, work, args) {
		const parent = active;

		active = owner;

		try {
			return work(...args);
		} finally {
			active = parent;
		}
	}

	/** 予約の種類に合わせて、所有する番号とホスト側の処理を同時に外す。 */
	function remove(owners, id) {
		owners.get(id)?.delete(id);
		owners.delete(id);

		if (owners === frameOwners) {
			global.cancelAnimationFrame(id);
		} else {
			global.clearTimeout(id);
		}
	}

	/** 同期評価中は以前の予約の取消を保留する。ホストへ直接登録した番号は対象外。 */
	function cancel(owners, id) {
		const collection = owners.get(id);

		if (evaluating && collection) {
			evaluating.removed.push([owners, id, collection]);
		} else {
			remove(owners, id);
		}
	}

	/** 処理中に所有者が破棄された番号や、別の所有者に再利用された番号は触らない。 */
	function cancelAll(entries) {
		for (const [owners, id, collection] of entries) {
			if (owners.get(id) === collection) {
				remove(owners, id);
			}
		}
	}

	/** 今回初めて実行したモジュールだけを記録し、評価に失敗したら解除して返す。 */
	function evaluate(work) {
		const parent = evaluating;
		const started = new Set();
		const removed = [];

		evaluating = { started, removed };

		try {
			if (guard(work)) {
				cancelAll(removed);
				return null;
			}

			// 後処理の require で初めて実行したモジュールも同じ Set に加わり、このループで解除する。
			for (const scope of started) {
				scope.dispose();
			}

			return started;
		} finally {
			evaluating = parent;
		}
	}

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
		const owner = { timers: new Set(), frames: new Set(), stopped: false };
		const cleanups = new Set();
		const keys = new Set();

		/** 1 回限りの予約は呼び出す前に外し、同じ処理からの再予約を妨げない。 */
		function schedule(owners, request, repeat, callback, args) {
			// 共有関数からの予約も、その関数を呼び出した版の終了時に止める。
			const target = active ?? owner;

			if (owner.stopped || target.stopped) {
				return 0;
			}

			if (typeof callback !== "function") {
				throw new TypeError(__ruvoMessage("js.timer_function"));
			}

			const collection = owners === frameOwners ? target.frames : target.timers;
			const id = request.call(global, (...values) => {
				if (owners.get(id) !== collection) {
					return;
				}

				if (!repeat) {
					owners.delete(id);
					collection.delete(id);
				}

				runAs(target, callback, values);
			}, ...args);

			owners.get(id)?.delete(id);
			owners.set(id, collection);
			collection.add(id);
			return id;
		}

		const evaluate = factory({
			setTimeout: (callback, ...args) =>
				schedule(timerOwners, global.setTimeout, false, callback, args),
			setInterval: (callback, ...args) =>
				schedule(timerOwners, global.setInterval, true, callback, args),
			clearTimeout: (id) => cancel(timerOwners, id),
			clearInterval: (id) => cancel(timerOwners, id),
			requestAnimationFrame: (callback) =>
				schedule(frameOwners, global.requestAnimationFrame, false, callback, []),
			cancelAnimationFrame: (id) => cancel(frameOwners, id),
		});

		/** 入れ子の import から戻ったら呼び出し元に所有権を戻す。 */
		function run(...args) {
			const parent = current;

			evaluating?.started.add(scope);
			current = { cleanups, keys };

			try {
				return runAs(owner, evaluate, args);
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
			if (owner.stopped) {
				return;
			}

			owner.stopped = true;

			for (const id of owner.timers) {
				remove(timerOwners, id);
			}

			for (const id of owner.frames) {
				remove(frameOwners, id);
			}

			for (const cleanup of cleanups) {
				runAs(owner, guard, [cleanup]);
			}

			cleanups.clear();
		}

		const scope = { run, factory, dispose, keys, exports: null, deps: new Set() };

		return scope;
	}

	return { makeRecord: record, evaluate };
}
