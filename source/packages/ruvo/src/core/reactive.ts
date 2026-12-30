// 依存の自動追跡と計算値のキャッシュ、副作用の購読と解除を管理する。
import { message } from "ruvo/messages";


type Run = () => void;
type Cleanup = void | Run;
export type Source = { version: number; listeners: Set<Run>; viewers?: Set<Scope> };
export type Dependencies = Map<Source, number>;
/** Provider の値は描画ごとに分け、参照中の部品を探すための購読先だけを引き継ぐ。 */
export type Provided = { context: object; value: unknown; source: Source };
/** 画面のうち単独で評価し直せる範囲。コンポーネントごとに一つ持ち、破棄まで使い続ける。 */
export type Scope = {
	readonly parent: Scope | null;
	dependencies: Dependencies;
	/** 最後の評価の読み取り。ないときは、予約されれば必ず評価し直す。 */
	reads?: Reads;
	/** この範囲が `Provider` のときに、子孫へ渡す値。 */
	provided?: Provided;
	/** この範囲より下の要素に足す、クラスごとの指定と、その比較用の文字列。 */
	parts?: Record<string, { class?: string; style?: unknown }>;
	partsKey?: string;
};
export type Computed<T> = { readonly value: T };
/** 副作用が直接読んだ状態と、読んだ計算値の結果。計算値が同じなら再実行を省くために分けて持つ。 */
export type Reads = { direct: Set<Source>; derived: Map<Computed<unknown>, unknown> };

// SDK を再評価しても以前作った状態のアクセサと同じ追跡先・実行待ち集合を使う。
type Graph = {
	tracking?: Dependencies;
	reads?: Reads;
	pending: Set<Run>;
	outdated: Set<Scope>;
};
const host = globalThis as typeof globalThis & { __ruvoGraph?: Graph };
const graph: Graph = host.__ruvoGraph ??= {
	pending: new Set<Run>(),
	outdated: new Set<Scope>(),
};
const { pending } = graph;
/** 評価し直す必要がある範囲。描画に失敗した場合は、次の描画まで残す。 */
export const outdated: Set<Scope> = graph.outdated;

/** すべての処理を順に実行する。例外は集め、残りの処理を止めない。 */
export function runAll(works: Iterable<Run>, errors: unknown[]): void {
	for (const work of works) {
		try {
			work();
		} catch (error) {
			errors.push(error);
		}
	}
}

/** 集めた例外を伝える。一件ならそのまま、複数なら全件の説明を持つ例外にまとめる。 */
export function raise(errors: unknown[]): void {
	if (errors.length === 0) {
		return;
	}

	if (errors.length === 1) {
		throw errors[0];
	}

	throw new AggregateError(errors, errors.map(String).join("\n"));
}

/**
 * 処理中に実際に読んだ依存だけを記録し、例外時も親の追跡を復元する。
 * 例外で中断した処理の依存が必要な場合は、記録先を渡す。
 * `reads` を渡した処理だけが、直接の読み取りと計算値の結果を区別する。
 */
export function observe<T>(
	work: () => T,
	dependencies: Dependencies = new Map(),
	reads?: Reads,
): { value: T; dependencies: Dependencies } {
	const parent = graph.tracking;
	const parentReads = graph.reads;

	graph.tracking = dependencies;
	graph.reads = reads;

	try {
		return { value: work(), dependencies };
	} finally {
		graph.tracking = parent;
		graph.reads = parentReads;
	}
}

/**
 * 依存を記録せずに実行する。状態を書き込む公開の関数が effect の中から呼ばれても、
 * 呼び出し元を書き込む先の状態に購読させないために使う。
 */
export function untracked<T>(work: () => T): T {
	const parent = graph.tracking;
	const parentReads = graph.reads;

	graph.tracking = undefined;
	graph.reads = undefined;

	try {
		return work();
	} finally {
		graph.tracking = parent;
		graph.reads = parentReads;
	}
}

/** 読み取った時点の世代を記録し、同じ依存を二重登録しない。 */
function record(source: Source): void {
	const { tracking } = graph;

	if (tracking && !tracking.has(source)) {
		tracking.set(source, source.version);
	}
}

/** 状態を直接読んだことを記録する。 */
export function read(source: Source): void {
	record(source);
	graph.reads?.direct.add(source);
}

/** 計算値の結果を記録する。一度の処理で違う結果を読んだら、次の比較では必ず変更とみなす。 */
function recordValue(item: Computed<unknown>, value: unknown): void {
	const derived = graph.reads?.derived;

	if (!derived) {
		return;
	}

	const changed = derived.has(item) && !Object.is(derived.get(item), value);

	derived.set(item, changed ? {} : value);
}

/**
 * 変更を通知し、画面の評価が必要かを返す。
 * 同時に複数の依存が変わっても、同じ副作用と範囲は一度だけ予約する。
 */
export function invalidate(source: Source): boolean {
	source.version++;

	for (const run of source.listeners) {
		pending.add(run);
	}

	if (!source.viewers?.size) {
		return false;
	}

	for (const scope of source.viewers) {
		outdated.add(scope);
	}

	return true;
}

/**
 * 前に読んだ値がすべて同じなら、いまの依存を返す。直接読んだ状態は世代を比べ、
 * 計算値は読んだ順に求め直して結果を比べる。違いがあれば null を返す。
 */
function revalidate(reads: Reads, dependencies: Dependencies): Dependencies | null {
	const next: Dependencies = new Map();

	for (const source of reads.direct) {
		if (dependencies.get(source) !== source.version) {
			return null;
		}

		next.set(source, source.version);
	}

	try {
		const { value } = observe(() => {
			for (const [item, previous] of reads.derived) {
				if (!Object.is(item.value, previous)) {
					return false;
				}
			}

			return true;
		}, next);

		return value ? next : null;
	} catch {
		// 計算の例外は、評価し直して読んだときに扱う。
		return null;
	}
}

/**
 * 予約された範囲が読んだ値が変わっていなければ、予約を取り消して購読を移し、true を返す。
 */
export function settle(scope: Scope): boolean {
	const { reads } = scope;

	// 計算値を読んでいなければ、予約は直接読んだ状態の変更を意味する。
	if (!reads?.derived.size) {
		return false;
	}

	const next = revalidate(reads, scope.dependencies);

	return next !== null && !watch(scope, next, reads);
}

/** 確定した評価の依存だけを購読する。評価中に変わっていれば、もう一度予約して true を返す。 */
export function watch(scope: Scope, dependencies: Dependencies, reads?: Reads): boolean {
	scope.reads = reads;

	for (const source of scope.dependencies.keys()) {
		if (!dependencies.has(source)) {
			source.viewers?.delete(scope);
		}
	}

	for (const source of dependencies.keys()) {
		source.viewers ??= new Set();
		source.viewers.add(scope);
	}

	scope.dependencies = dependencies;

	if (stale(dependencies)) {
		outdated.add(scope);
		return true;
	}

	outdated.delete(scope);
	return false;
}

/** 失敗した評価が読んだ依存も購読に加える。直したときに、もう一度評価できるようにする。 */
export function retain(scope: Scope, dependencies: Dependencies): void {
	scope.reads = undefined;

	for (const [source, version] of dependencies) {
		if (!scope.dependencies.has(source)) {
			scope.dependencies.set(source, version);
		}

		source.viewers ??= new Set();
		source.viewers.add(scope);
	}
}

/** 画面から外れた範囲の購読と予約を取り消す。 */
export function unwatch(scope: Scope): void {
	for (const source of scope.dependencies.keys()) {
		source.viewers?.delete(scope);
	}

	scope.dependencies = new Map();
	scope.reads = undefined;
	outdated.delete(scope);
}

/** 計算後に依存が一つでも変更されたかを調べる。 */
export function stale(dependencies: Dependencies): boolean {
	for (const [source, version] of dependencies) {
		if (source.version !== version) {
			return true;
		}
	}

	return false;
}

/**
 * 読み取り時にだけ再計算する。入れ子の計算値は依存元を親へ渡す。
 * 計算値から状態への一方向参照だけを残し、未使用の計算値を GC 可能にする。
 */
export function computed<T>(evaluate: () => T): Computed<T> {
	let cache: { value: T; dependencies: Dependencies } | undefined;
	let evaluating = false;

	const item: Computed<T> = {
		/** 計算中の自分自身への参照は循環とみなす。 */
		get value(): T {
			if (evaluating) {
				throw new Error(message("reactive.cycle"));
			}

			if (!cache || stale(cache.dependencies)) {
				const dependencies: Dependencies = new Map();

				evaluating = true;

				try {
					cache = observe(evaluate, dependencies);
				} catch (error) {
					// 例外を捕捉した呼び出し元も、値が直ったことを知る必要がある。
					for (const source of dependencies.keys()) {
						read(source);
					}

					throw error;
				} finally {
					evaluating = false;
				}
			}

			for (const source of cache.dependencies.keys()) {
				record(source);
			}

			recordValue(item, cache.value);
			return cache.value;
		},
	};

	return item;
}

/** 変更のあった副作用だけを一巡させる。再予約分は次の巡回で処理する。 */
export function runEffects(errors: unknown[]): void {
	const works = [...pending].map((run) => () => {
		if (pending.delete(run)) {
			run();
		}
	});

	runAll(works, errors);
}

/** 次の巡回で実行する副作用が残っているか調べる。 */
export function hasEffects(): boolean {
	return pending.size > 0;
}

/** 無限更新を検出した際は、別の操作に予約を持ち越さない。 */
export function cancelEffects(): void {
	pending.clear();
}

/**
 * 副作用を購読し、解除関数を返す。条件分岐の切り替えで使わなくなった依存を外す。
 * 変わった状態を計算値だけから読んでいて、計算の結果が同じなら再実行しない。
 */
export function subscribe(work: () => Cleanup): Run {
	let dependencies: Dependencies = new Map();
	let reads: Reads = { direct: new Set(), derived: new Map() };
	let cleanup: Cleanup;
	let active = true;

	/** 状態の購読だけを外す。 */
	function unlisten(): void {
		for (const source of dependencies.keys()) {
			source.listeners.delete(run);
		}

		dependencies.clear();
	}

	/** 前の購読と後処理を先に片付ける。解除と再評価が重なっても一度だけ実行する。 */
	function release(): void {
		unlisten();
		// 解除関数が残っていても、読んだ計算値とその結果を手放す。
		reads = { direct: new Set(), derived: new Map() };

		const previous = cleanup;

		cleanup = undefined;
		previous?.();
	}

	/** 読んだ依存を購読する。処理中の書き込みも取りこぼさない。 */
	function listen(next: Dependencies): void {
		dependencies = next;

		for (const source of dependencies.keys()) {
			source.listeners.add(run);
		}

		if (stale(dependencies)) {
			pending.add(run);
		}
	}

	/** 前回と同じ値しか読めないなら、後処理をせずに購読だけを新しい依存へ移す。 */
	function keep(): boolean {
		const next = revalidate(reads, dependencies);

		if (!next) {
			return false;
		}

		// 計算の途中で解除された場合は、購読を戻さない。
		if (active) {
			unlisten();
			listen(next);
		}

		return true;
	}

	/** 予約された副作用を、読んだ値が変わったときだけ実行する。 */
	function run(): void {
		if (!keep()) {
			execute();
		}
	}

	/** 新しい依存を一度だけ購読する。失敗しても、依存が変わればもう一度実行する。 */
	function execute(): void {
		const errors: unknown[] = [];

		runAll([release], errors);

		if (active) {
			const next: Dependencies = new Map();

			reads = { direct: new Set(), derived: new Map() };
			runAll([() => { cleanup = observe(work, next, reads).value; }], errors);

			if (active) {
				listen(next);
			} else {
				// 処理中に自分を解除した場合も、返された後処理を実行する。
				runAll([release], errors);
			}
		}

		raise(errors);
	}

	/** 予約と購読を外し、後処理を実行する。 */
	function stop(): void {
		active = false;
		pending.delete(run);
		release();
	}

	try {
		execute();
	} catch (error) {
		// 呼び出し元は解除関数を受け取れないため、購読を残さない。
		stop();
		throw error;
	}

	return stop;
}
