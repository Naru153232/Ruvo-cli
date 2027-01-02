// state、useState、useEffect と、コンポーネントを呼び出す処理。
import { computed as createComputed, invalidate, read, subscribe } from "ruvo/reactive";
import type { Computed, Provided, Scope, Source } from "ruvo/reactive";
import { batch, runtime, schedule } from "ruvo/runtime";
import type { Child, Component } from "ruvo/jsx-runtime";
import type { Cleanup, EffectCell, Hooks, Phases, State, StateCell, Work } from "ruvo/runtime";

// `key` 引数は compiler が変数名から付け、ファイル編集後の再評価でも state を引き継ぐ。

/** 描画中のコンポーネント。 */
let current: {
	previous: Hooks;
	next: Hooks;
	index: number;
	reloaded: boolean;
	work: Work;
	/** この部品の範囲。親をたどって Provider の値を探す。 */
	scope: Scope | undefined;
	providers: Map<Scope, Provided>;
} | null = null;

/** 値の種類。null、配列、日付などは、普通のオブジェクトと区別する。 */
const typeName = (value: unknown) =>
	typeof value === "object" ? Object.prototype.toString.call(value) : typeof value;

/** state の入れ物を作る。 */
function createState(initial: unknown, lazy: boolean): StateCell {
	const source: Source = { version: 0, listeners: new Set() };
	// 関数を遅延初期化とみなすのは useState だけ。state() は値として持つ。
	let value = lazy && typeof initial === "function" ? (initial as () => unknown)() : initial;
	const cell: StateCell = {
		kind: "state",
		initial: typeName(initial),
		/** 状態を計算値・副作用・描画の依存として登録する。 */
		get value() {
			read(source);
			return value;
		},
		/** 値が変わったときだけ、現在の購読先を更新する。 */
		set value(next) {
			if (Object.is(next, value)) {
				return;
			}

			value = next;
			batch(() => {
				if (invalidate(source)) {
					schedule();
				}
			});
		},
		set: (next) => {
			cell.value =
				typeof next === "function" ? (next as (previous: unknown) => unknown)(value) : next;
		},
	};

	return cell;
}

/** 描画中でも部品の state にしない入れ物を作る。SDK が読み込みの状態に使う。 */
export function createCell<T>(initial: T): State<T> {
	return createState(initial, false) as State<T>;
}

/** 描画中の部品の範囲。描画の外では undefined。 */
export function renderingScope(): Scope | undefined {
	return current?.scope;
}

/**
 * `key` の値を置く名前を、描画中の部品の中で重ならないように決める。
 * compiler は関数ごとにキーを付けるので、部品がほかの関数やカスタムフックを呼ぶと、
 * 同じキーが一度の描画に何度も現れる。2 回目からは呼び出しの順の番号を足して分ける。
 */
function uniqueName(key: string): string {
	return current!.next.has(key) ? `${key}#${current!.index++}` : key;
}

/** 描画中のコンポーネントの state。描画をまたいで保つ。 */
function componentState(initial: unknown, key: string | undefined, lazy = false): StateCell {
	const { previous, next, reloaded } = current!;
	const name = key === undefined ? `#${current!.index++}` : uniqueName(key);
	const found = previous.get(name);
	const kept = found?.kind === "state" && (!reloaded || found.initial === typeName(initial));
	const cell = kept ? (found as StateCell) : createState(initial, lazy);

	next.set(name, cell);
	return cell;
}

/**
 * コンポーネント内でもファイル直下でも宣言できる state。`.value` を読み書きする。
 * オブジェクトの中身を変えるだけでは描き直さない。
 */
export function state<T>(initial: T, key?: string): State<T> {
	if (current) {
		return componentState(initial, key) as State<T>;
	}

	if (key !== undefined) {
		runtime.engine?.useStateKey?.(key);
	}

	const found = key === undefined ? undefined : runtime.states.get(key);

	if (found && found.initial === typeName(initial)) {
		return found as State<T>;
	}

	const cell = createState(initial, false);

	if (key !== undefined) {
		runtime.states.set(key, cell);
	}

	return cell as State<T>;
}

/** コンポーネント内の state と更新関数。 */
export function useState<T>(
	initial: T | (() => T),
	key?: string,
): [T, (next: T | ((previous: T) => T)) => void] {
	if (!current) {
		throw new Error("ruvo: hooks can only be called while a component renders");
	}

	const cell = componentState(initial, key, true);

	return [cell.value as T, cell.set as (next: T | ((previous: T) => T)) => void];
}

/**
 * 描画の後に実行し、依存が変われば片付けてやり直す。
 * 依存配列を省くと、関数の中で読んだ state と computed を自動で追跡する。`captured` は
 * compiler が足す、関数が参照する属性やローカル変数の一覧。どちらかが変わると再実行する。
 * compiler を通らないコードには `captured` がないため、描画のたびにも再実行する。
 */
export function useEffect(effect: () => Cleanup, deps?: unknown[], captured?: unknown[]): void {
	runHook(effect, deps, captured, false);
}

/**
 * `ref` が決まった直後に、どの useEffect よりも先に実行する。ほかの部品の useEffect が
 * 使う物を用意するときに使う。引数は useEffect と同じ。
 */
export function useLayoutEffect(
	effect: () => Cleanup,
	deps?: unknown[],
	captured?: unknown[],
): void {
	runHook(effect, deps, captured, true);
}

/** 描画に成功したときだけ、参照や effect を呼ぶ前に新しい値を公開する。 */
export function publish(work: () => void): void {
	if (!current) {
		throw new Error("ruvo: hooks can only be called while a component renders");
	}

	current.work.push(["publish", work]);
}

/** useEffect と useLayoutEffect の本体。 */
function runHook(
	effect: () => Cleanup,
	deps: unknown[] | undefined,
	captured: unknown[] | undefined,
	layout: boolean,
): void {
	if (deps) {
		hookEffect(effect, deps, layout);
		return;
	}

	const cell = effectCell(layout);

	// 子や兄弟の評価に失敗しても、購読中の関数は前の画面のままにする。
	publish(() => { cell.latest = effect; });

	if (cell.ran && captured && same(cell.deps, captured)) {
		return;
	}

	scheduleEffect(cell, captured, () => {
		let stop: (() => void) | undefined;

		try {
			batch(() => { stop = subscribe(() => cell.latest!()); });
		} catch (error) {
			// 始められなかった購読は残っていないため、次の描画でもう一度試す。
			stop?.();
			cell.ran = false;
			throw error;
		}

		return stop;
	});
}

/** この描画の位置にある effect の入れ物を返す。なければ作る。 */
function effectCell(layout: boolean): EffectCell {
	if (!current) {
		throw new Error("ruvo: hooks can only be called while a component renders");
	}

	const name = `#${current.index++}`;
	const found = current.reloaded ? undefined : current.previous.get(name);
	const cell: EffectCell =
		found?.kind === "effect"
			? found
			: { kind: "effect", ran: false, deps: undefined, cleanup: undefined, layout };

	current.next.set(name, cell);
	return cell;
}

/** 依存の一覧がすべて同じ値かを調べる。 */
function same(before: unknown[] | undefined, after: unknown[]): boolean {
	return (
		before !== undefined &&
		before.length === after.length &&
		after.every((value, i) => Object.is(value, before[i]))
	);
}

/** 解除中にもう一度描画しても、同じ後処理は一度しか呼ばない。 */
function cleanupEffect(cell: EffectCell): void {
	const cleanup = cell.cleanup;

	cell.cleanup = undefined;
	cleanup?.();
}

/** 外れた部品の開始予約を無効にし、開始済みの購読を元の順番で解除する。 */
export function releaseEffect(phases: Phases, cell: EffectCell): void {
	phases.publish.push(() => {
		cell.owner = undefined;
		cell.latest = undefined;
	});

	if (cell.cleanup) {
		phases[cell.layout ? "detach" : "cleanups"].push(() => cleanupEffect(cell));
	}
}

/** 前の購読の解除と新しい購読の開始を別の段階に予約する。 */
function scheduleEffect(cell: EffectCell, deps: unknown[] | undefined, start: () => Cleanup): void {
	const owner = Symbol();

	// 予約した描画が失敗したら、前の所有者と購読には触れない。
	publish(() => {
		cell.owner = owner;
		cell.ran = false;
	});

	if (cell.cleanup) {
		current!.work.push([cell.layout ? "detach" : "cleanups", () => {
			if (cell.owner === owner) {
				cleanupEffect(cell);
			}
		}]);
	}

	current!.work.push([cell.layout ? "attach" : "effects", () => {
		if (cell.owner !== owner) {
			return;
		}

		cell.ran = true;
		cell.deps = deps;
		const cleanup = start();

		if (cell.owner === owner) {
			cell.cleanup = cleanup;
		} else {
			// 開始中の render() がこの部品を外したか、新しい購読に切り替えた。
			cleanup?.();
		}
	}]);
}

/** 依存を指定した effect の本体。描画をまたいで保つ入れ物を返す。 */
function hookEffect(effect: () => Cleanup, deps: unknown[], layout = false): EffectCell {
	const cell = effectCell(layout);

	if (!cell.ran || !same(cell.deps, deps)) {
		scheduleEffect(cell, deps, effect);
	}

	return cell;
}

/** コンポーネントを呼び出し、結果とその hooks を返す。描画の後の処理は `work` に加える。 */
export function runComponent(
	component: (props: any) => Child,
	props: unknown,
	previous: Hooks,
	reloaded: boolean,
	work: Work,
	scope?: Scope,
	providers: Map<Scope, Provided> = new Map(),
): { rendered: Child; hooks: Hooks } {
	const hooks: Hooks = new Map();
	const outer = current;

	current = { previous, next: hooks, index: 0, reloaded, work, scope, providers };

	try {
		return { rendered: component(props), hooks };
	} finally {
		current = outer;
	}
}


/** キー付きの effect が最初の描画で返した解除関数。後の描画でも同じものを返す。 */
const stoppers = new WeakMap<EffectCell, () => void>();

/**
 * コンポーネント内の計算値。`key` は compiler が、state とモジュール直下の値だけを
 * 参照する関数に付ける。キーがあれば最初の描画で作ったものを使い回し、キャッシュを保つ。
 * ファイルを編集して再読み込みしたときは作り直す。
 */
export function computed<T>(evaluate: () => T, key?: string): Computed<T> {
	if (!current || key === undefined) {
		return createComputed(evaluate);
	}

	const name = uniqueName(`computed:${key}`);
	const found = current.reloaded ? undefined : current.previous.get(name);
	const cell = found?.kind === "state" ? found : createState(createComputed(evaluate), false);

	current.next.set(name, cell);
	return cell.value as Computed<T>;
}

/**
 * 読み取った状態が変わるたびに副作用を実行する。戻り値で購読を解除できる。
 * コンポーネント内では描画に成功してから購読し、破棄時にも解除する。
 * `key` は compiler が、state とモジュール直下の値だけを参照する関数に付ける。
 * キーがあれば、依存しない再描画では購読し直さない。
 */
export function effect(work: () => Cleanup, key?: string): () => void {
	let stop: (() => void) | undefined;
	let stopped = false;

	/** 初回の副作用で状態を変更した場合も更新回数を制限する。 */
	function start(): () => void {
		if (!stopped) {
			try {
				batch(() => { stop = subscribe(work); });
			} catch (error) {
				stop?.();
				throw error;
			}
		}

		return () => stop?.();
	}

	/** 以後の購読を止め、現在の購読を解除する。 */
	function halt(): void {
		stopped = true;
		stop?.();
	}

	if (current && key !== undefined) {
		const name = `effect:${key}`;
		const cell: EffectCell = hookEffect(() => {
			try {
				return start();
			} catch (error) {
				// 始められなかった購読は残っていないため、次の描画でもう一度試す。
				cell.ran = stopped;
				throw error;
			}
		}, [name]);
		const kept = stoppers.get(cell);

		// 同じキーの購読が続いていれば、この描画で作った関数は使わない。
		if (kept && cell.ran && cell.deps?.[0] === name) {
			return kept;
		}

		current.work.push(["publish", () => { stoppers.set(cell, halt); }]);
		return halt;
	}

	if (current) {
		useEffect(start, [work]);
	} else {
		const cleanup = start();

		if (!runtime.busy) {
			runtime.engine?.onDispose?.(cleanup);
		}
	}

	return halt;
}

/** `createContext` が返す入れ物。`Provider` で囲んだ中の部品は `useContext` で値を読む。 */
export type Context<T> = {
	Provider: Component<{ value: T; children?: Child }>;
	/** `Provider` の外で読んだときの値。 */
	readonly defaultValue: T;
};

/** 部品の間で、props を順に渡さずに値を届ける入れ物を作る。ファイルの直下で呼ぶ。 */
export function createContext<T>(defaultValue: T): Context<T> {
	const context: Context<T> = {
		defaultValue,
		Provider: (props) => {
			const { scope, providers, work } = current!;
			const previous = scope?.provided;
			const { value } = props;

			if (scope && (previous?.context !== context || !Object.is(previous.value, value))) {
				const source = previous?.source ?? { version: 0, listeners: new Set<() => void>() };
				const provided = { context, value, source };

				providers.set(scope, provided);
				work.push(["publish", () => { scope.provided = provided; }]);
			}

			return props.children;
		},
	};

	// ファイルを保存して作り直しても、中の部品の state を保つ。
	(context.Provider as { $$ruvo?: string }).$$ruvo = "ruvo/state#Provider";

	return context;
}

/** 一番近い `Provider` の値を読む。 */
export function useContext<T>(context: Context<T>): T {
	if (!current) {
		throw new Error("ruvo: hooks can only be called while a component renders");
	}

	for (let scope: Scope | null | undefined = current.scope; scope; scope = scope.parent) {
		const provided = current.providers.get(scope) ?? scope.provided;

		if (provided?.context === context) {
			read(provided.source);
			return provided.value as T;
		}
	}

	return context.defaultValue;
}

/** 描画をまたいで同じ `{ current }` を返す。書き換えても描き直さない。 */
export function useRef<T>(initial: T): { current: T } {
	return useState<{ current: T }>(() => ({ current: initial }))[0];
}

/** `deps` が変わったときだけ計算し直す。ファイルを編集して再読み込みしたときも計算し直す。 */
export function useMemo<T>(create: () => T, deps: unknown[]): T {
	const memo = useRef<{ deps: unknown[]; value: T } | null>(null);

	if (current!.reloaded || !memo.current || !same(memo.current.deps, deps)) {
		memo.current = { deps, value: create() };
	}

	return memo.current.value;
}

/** `deps` が変わるまで同じ関数を返す。 */
export function useCallback<F extends (...args: any[]) => unknown>(callback: F, deps: unknown[]): F {
	return useMemo(() => callback, deps);
}

/**
 * 更新のしかたを `reducer` にまとめた state。React と同じく `dispatch` は描画をまたいで
 * 同じ関数で、最後に描画できた `reducer` を使う。`init` があれば `init(initial)` が最初の値になる。
 */
export function useReducer<S, A>(
	reducer: (state: S, action: A) => S,
	initial: S,
): [S, (action: A) => void];
export function useReducer<S, A, I>(
	reducer: (state: S, action: A) => S,
	initial: I,
	init: (initial: I) => S,
): [S, (action: A) => void];
export function useReducer<S, A, I>(
	reducer: (state: S, action: A) => S,
	initial: I,
	init?: (initial: I) => S,
): [S, (action: A) => void] {
	const [value, setValue] = useState<S>(() => (init ? init(initial) : (initial as unknown as S)));
	const latest = useRef(reducer);

	// 兄弟の描画が失敗しても、表示中のボタンは前の更新方法で動く。
	publish(() => { latest.current = reducer; });

	const [dispatch] = useState(() => (action: A) => {
		setValue((previous) => latest.current(previous, action));
	});

	return [value, dispatch];
}
