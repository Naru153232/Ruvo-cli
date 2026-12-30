// 一回の描画での依存、操作と後片付けを集め、成功時だけまとめて反映する。
import { observe, outdated, raise, read, retain, runAll, settle, unwatch, watch } from "ruvo/reactive";
import type { Dependencies, Reads, Scope } from "ruvo/reactive";
import { discardCommands, runtime } from "ruvo/runtime";
import type { Instance, Pass } from "ruvo/runtime";

/** 部品へ到達するためにたどる祖先を、登録済みの位置まで集める。 */
function addPath(path: Set<Scope>, scope: Scope): void {
	let above = scope.parent;

	while (above && !path.has(above)) {
		path.add(above);
		above = above.parent;
	}
}

/** 予約された範囲と、そこへたどる祖先を集める。 */
function createPass(full: boolean): Pass {
	// 読んだ計算値の結果が変わらない範囲は、評価し直さない。
	if (!full) {
		for (const scope of [...outdated]) {
			settle(scope);
		}
	}

	const stale = new Set(outdated);
	const path = new Set<Scope>();

	for (const scope of stale) {
		addPath(path, scope);
	}

	return {
		ops: [],
		publish: [],
		detach: [],
		attach: [],
		cleanups: [],
		effects: [],
		full,
		stale,
		path,
		providers: new Map(),
		scope: runtime.scope,
		evaluated: [],
		released: [],
	};
}

/**
 * 差分を commit する。コンポーネントが例外を出せば何も変えない。
 * 状態の変更では依存する範囲だけを、render とコードの保存では全体を評価する。
 */
export function runPass(full: boolean, commitTree: (pass: Pass) => void): void {
	runtime.dirty = false;
	const pass = createPass(full);

	if (!full && !pass.stale.size) {
		return;
	}

	const start = runtime.commands?.length ?? 0;

	try {
		commitTree(pass);
	} catch (error) {
		discardCommands(start);
		throw error;
	}

	pass.released.forEach(unwatch);

	for (const [scope, dependencies, reads] of pass.evaluated) {
		if (watch(scope, dependencies, reads)) {
			runtime.dirty = true;
		}
	}

	const errors: unknown[] = [];

	runAll(pass.publish, errors);
	runAll([...pass.detach, ...pass.attach, ...pass.cleanups, ...pass.effects], errors);
	raise(errors);
}

/** 同じ Provider の値の変更は読んだ子へ、新しい種類への切り替えは既定値を読んだ子にも届ける。 */
export function updateProvider(pass: Pass, scope: Scope): void {
	const next = pass.providers.get(scope);
	const before = scope.provided;

	if (!next || !before || pass.full) {
		return;
	}

	if (before.context !== next.context) {
		// 新しい Context を既定値や外の Provider から読んでいた子も、参照先を選び直す。
		pass.full = true;
		return;
	}

	for (const viewer of before.source.viewers ?? []) {
		pass.stale.add(viewer);
		addPath(pass.path, viewer);
	}
}

/**
 * 範囲の評価中に読んだ状態を記録する。失敗したときは、表示中の範囲の購読に加える。
 * まだ画面にない範囲の依存は、それを表示しようとした親に渡す。
 */
export function track(pass: Pass, scope: Scope, shown: boolean, work: () => Instance): Instance {
	const dependencies: Dependencies = new Map();
	const reads: Reads = { direct: new Set(), derived: new Map() };

	try {
		const { value } = observe(work, dependencies, reads);

		pass.evaluated.push([scope, dependencies, reads]);

		return value;
	} catch (error) {
		if (shown) {
			retain(scope, dependencies);
		} else {
			for (const source of dependencies.keys()) {
				read(source);
			}
		}

		throw error;
	}
}

/** 途中で失敗した評価が加えた操作を取り消すための位置。 */
export function mark(pass: Pass): () => void {
	const { ops, publish, detach, attach, cleanups, effects, evaluated, released, scope } = pass;
	const { full, restyle } = pass;
	const start = runtime.commands?.length ?? 0;
	const lists = [ops, publish, detach, attach, cleanups, effects, evaluated, released];
	const lengths = lists.map((list) => list.length);

	return () => {
		discardCommands(start);
		lists.forEach((list, i) => {
			list.length = lengths[i]!;
		});
		pass.scope = scope;
		pass.full = full;
		pass.restyle = restyle;
	};
}
