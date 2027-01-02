/**
 * 開発サーバーから届く変更だけを評価する。配布用のアプリには含めない。
 */
function developmentModules(modules, load, guard, addLog) {
	const { makeRecord, evaluate } = moduleScopes(guard);

	if (addLog) {
		forwardConsole(addLog);
	}

	/** 受け取ったが、まだ反映していない関数。 */
	const pending = new Map();
	/** 削除も次回の成功時まで保留して、失敗前の処理を止めない。 */
	const deleted = new Set();
	let retryReset = false;

	/** 変わったモジュールと、それを読み込んでいるモジュールをすべて集める。 */
	function collectStale() {
		const stale = new Set(pending.keys());

		for (let size = -1; size !== stale.size; ) {
			size = stale.size;

			for (const [id, record] of modules) {
				const affected = [...record.deps].some((dep) => stale.has(dep) || !modules.has(dep));

				if (affected) {
					stale.add(id);
				}
			}
		}

		return stale;
	}

	/** 変更のなかった遅延モジュールも、今回初めて実行したものは未評価の状態へ戻す。 */
	function restore(before, started) {
		modules.clear();

		for (const [id, record] of before) {
			// 公開値や例外、依存のほか、予約の所有者も新しくする。
			modules.set(id, started.has(record) ? makeRecord(record.factory) : record);
		}
	}

	/**
	 * 受け取ったモジュールを反映する。評価し直すのは、変わったものと、それを使うものだけ。
	 * 失敗時にはモジュールを戻す。確定済みの画面は SDK の状態と一致させるため維持する。
	 */
	function apply({ entry, removed, reset }) {
		const before = new Map(modules);

		for (const id of removed) {
			pending.delete(id);
			deleted.add(id);
		}

		for (const id of deleted) {
			modules.delete(id);
		}

		const stale = collectStale();
		// 未変更の依存ファイルにもトップレベルの state があるため、アプリ全体を再評価する。
		const restart = reset || retryReset;
		const runtime = modules.get("ruvo/runtime")?.exports?.runtime;
		const previous = runtime && { tree: runtime.tree, key: runtime.rootKey, states: runtime.states };

		if (runtime) {
			runtime.states = new Map(runtime.states);
		}

		if (restart) {
			for (const id of modules.keys()) {
				if (!/^ruvo(\/|$)/.test(id)) {
					stale.add(id);
				}
			}

			if (runtime) {
				runtime.states = new Map();
				runtime.rootKey = runtime.nextId++;
			}
		}

		for (const id of stale) {
			const factory = pending.get(id) ?? modules.get(id)?.factory;

			if (factory) {
				modules.set(id, makeRecord(factory));
			}
		}

		const failed = evaluate(() => void load(entry));

		retryReset = failed !== null && restart;

		if (failed) {
			// 描画に失敗した更新では、以前の画面とその値を使い続ける。
			if (previous && previous.tree === runtime.tree) {
				runtime.states = previous.states;
				runtime.rootKey = previous.key;
			}

			restore(before, failed);

			return false;
		}

		for (const [id, old] of before) {
			const next = modules.get(id);

			if (old === next) {
				continue;
			}

			old.dispose();

			for (const key of old.keys) {
				if (!next?.keys.has(key)) {
					runtime?.states.delete(key);
				}
			}
		}

		pending.clear();
		deleted.clear();
		return true;
	}

	return {
		/** モジュールの関数を受け取る。Engineが評価するコードから呼ばれる。 */
		define(id, factory) {
			deleted.delete(id);
			pending.set(id, factory);
		},
		/** 受け取ったモジュールを反映し、成功したら `"true"` を返す。 */
		apply: (json) => String(apply(JSON.parse(json))),
		/** 次の更新で評価し直す必要があるかを返す。 */
		isStale: (json) =>
			String(pending.size > 0 || deleted.size > 0 || retryReset || !modules.get(JSON.parse(json))?.exports),
	};
}

/**
 * ブラウザのconsoleに書いた記録を、開発サーバーにも渡す。開発者ツールへの表示は変えない。
 *
 * ただし、開発者ツールが示す呼び出し元はこの関数になる。
 */
function forwardConsole(addLog) {
	const levels = { debug: "debug", log: "info", info: "info", warn: "warn", error: "error" };

	for (const [name, level] of Object.entries(levels)) {
		const show = console[name];

		console[name] = (...values) => {
			show.apply(console, values);
			addLog(level, values);
		};
	}
}
