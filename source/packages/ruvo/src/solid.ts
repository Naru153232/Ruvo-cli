// npm の部品が `solid-js` と `solid-js/web` から読む名前を、Ruvo の機能で用意する。
// Solid の実装は含まない。部品は状態が変わるたびに評価し直すので、対象はアイコンのような
// 表示だけの部品に限る。
import { ErrorBoundary as Boundary, jsx } from "ruvo/jsx-runtime";
import type { Child, Component as RuvoComponent, ElementProps, VNode } from "ruvo/jsx-runtime";
import { untracked } from "ruvo/reactive";
import * as hooks from "ruvo/state";
import type { Context } from "ruvo/state";

export { Fragment, Suspense } from "ruvo/jsx-runtime";
export { lazy } from "ruvo/suspense";
export { batch } from "ruvo/runtime";
export { useContext } from "ruvo/state";
export type { Context } from "ruvo/state";

export type Accessor<T> = () => T;
export type Component<P = {}> = RuvoComponent<P>;
export type ParentProps<P = {}> = P & { children?: Child };

/** 部品の型定義が参照する、JSX の型。 */
export declare namespace JSX {
	type Element = Child;
	type SvgSVGAttributes<T> = ElementProps["svg"] & { ref?: T | ((element: T) => void) };
	type IntrinsicElements = ElementProps;
	type CSSProperties = Record<string, string | number | null | undefined>;
}

/** DOM がないので、部品にはサーバーと同じ、文字列だけを使う処理を選ばせる。 */
export const isServer = true;

/** 読み取りの関数と、更新の関数を返す。 */
export function createSignal<T>(
	initial: T,
): [Accessor<T>, (next: T | ((previous: T) => T)) => T] {
	const cell = hooks.state(initial);

	return [
		() => cell.value,
		(next) => untracked(() => {
			cell.value = typeof next === "function"
				? (next as (previous: T) => T)(cell.value)
				: next;

			return cell.value;
		}),
	];
}

/** 計算した値を読む関数を返す。 */
export function createMemo<T>(evaluate: () => T): Accessor<T> {
	const cell = hooks.computed(evaluate);

	return () => cell.value;
}

/** 読んだ状態が変わるたびに実行する。 */
export function createEffect(work: () => unknown): void {
	hooks.effect(() => {
		work();
	});
}

/** 初めて表示した後に、一度だけ実行する。 */
export function onMount(work: () => unknown): void {
	hooks.useEffect(() => {
		work();
	}, []);
}

/** 表示を終えるときに実行する。 */
export function onCleanup(work: () => void): void {
	hooks.useEffect(() => work, []);
}

/** 依存に加えずに読む。 */
export function untrack<T>(work: () => T): T {
	return untracked(work);
}

/** 部品の間で値を届ける入れ物を作る。 */
export function createContext<T>(defaultValue?: T): Context<T> {
	return hooks.createContext(defaultValue as T);
}

/** 属性を、名前の組ごとと残りに分ける。 */
export function splitProps(props: Record<string, any>, ...groups: string[][]): any[] {
	const rest = { ...props };
	const parts = groups.map((names) => {
		const part: Record<string, any> = {};

		for (const name of names) {
			if (name in rest) {
				part[name] = rest[name];
				delete rest[name];
			}
		}

		return part;
	});

	return [...parts, rest];
}

/** 属性を重ねる。後のものを優先し、`undefined` では上書きしない。 */
export function mergeProps(...sources: (Record<string, any> | undefined)[]): any {
	const merged: Record<string, any> = {};

	for (const source of sources) {
		for (const [name, value] of Object.entries(source ?? {})) {
			if (value !== undefined || !(name in merged)) {
				merged[name] = value;
			}
		}
	}

	return merged;
}

/** 子を読む関数を返す。 */
export function children(read: () => Child): Accessor<Child> {
	return read;
}

type ForProps = {
	each: readonly any[] | null | undefined | false;
	fallback?: Child;
	children: (item: any, index: Accessor<number>) => Child;
};

/** 配列の要素ごとに子を作る。 */
export function For(props: ForProps): Child {
	const items = props.each || [];

	return items.length
		? items.map((item, index) => props.children(item, () => index))
		: props.fallback;
}

type IndexProps = {
	each: readonly any[] | null | undefined | false;
	fallback?: Child;
	children: (item: Accessor<any>, index: number) => Child;
};

/** 配列の位置ごとに子を作る。 */
export function Index(props: IndexProps): Child {
	const items = props.each || [];

	return items.length
		? items.map((item, index) => props.children(() => item, index))
		: props.fallback;
}

type ShowProps = {
	when: unknown;
	keyed?: boolean;
	fallback?: Child;
	children?: Child | ((value: any) => Child);
};

/** 条件を満たすときの子を作る。関数の子には、値か、値を読む関数を渡す。 */
function matched(props: ShowProps): Child {
	const { when, keyed, children: content } = props;

	return typeof content === "function" ? content(keyed ? when : () => when) : content;
}

/** 条件を満たすときだけ子を表示する。 */
export function Show(props: ShowProps): Child {
	return props.when ? matched(props) : props.fallback;
}

/** `Switch` の中の選択肢。`Switch` が条件を読む。 */
export function Match(props: ShowProps): Child {
	return matched(props);
}

/** 入れ子の配列を、一列の配列にする。 */
function flatten(content: Child): Child[] {
	return Array.isArray(content) ? content.flatMap((child) => flatten(child)) : [content];
}

/** 条件を満たす最初の `Match` を表示する。 */
export function Switch(props: { fallback?: Child; children?: Child }): Child {
	const found = flatten(props.children).find((option) => {
		const node = option as VNode | null | undefined;

		return typeof node === "object" && node !== null && Boolean(node.props?.when);
	});

	return found ?? props.fallback;
}

/** 種類を実行時に決める要素。 */
export function Dynamic(props: { component?: VNode["type"]; [name: string]: any }): Child {
	const { component, ...rest } = props;

	return component ? jsx(component, rest) : null;
}

/** 描画の前に実行する指定は、`createEffect` と同じに扱う。 */
export const createRenderEffect = createEffect;

/** 値を作るための effect も、`createEffect` と同じに扱う。 */
export const createComputed = createEffect;

/** 後回しにする計算はないので、そのまま返す。 */
export function createDeferred<T>(read: Accessor<T>): Accessor<T> {
	return read;
}

/** 依存を指定して実行する。`defer` は最初の一回を飛ばす。 */
export function on<T>(
	dependencies: Accessor<T> | Accessor<unknown>[],
	work: (input: any, previousInput: any, previous: any) => unknown,
	options?: { defer?: boolean },
): (previous?: unknown) => unknown {
	let before: unknown;
	let skip = options?.defer ?? false;

	return (previous) => {
		const input = Array.isArray(dependencies)
			? dependencies.map((read) => read())
			: dependencies();

		if (skip) {
			skip = false;
			before = input;

			return previous;
		}

		const result = untracked(() => work(input, before, previous));

		before = input;

		return result;
	};
}

/** 所有者の仕組みはないので、関数をそのまま実行する。 */
export function createRoot<T>(work: (dispose: () => void) => T): T {
	return work(() => {});
}

export function getOwner(): null {
	return null;
}

export function runWithOwner<T>(_owner: unknown, work: () => T): T {
	return work();
}

/** 更新をすぐに反映する。 */
export function startTransition(work: () => void): Promise<void> {
	work();

	return Promise.resolve();
}

export function useTransition(): [Accessor<boolean>, typeof startTransition] {
	return [() => false, startTransition];
}

/** 選ばれた値と同じかを調べる関数を返す。 */
export function createSelector<T>(source: Accessor<T>): (key: T) => boolean {
	return (key) => Object.is(source(), key);
}

/** 次に `createUniqueId` へ渡す番号。 */
let nextId = 0;

/** 重ならない名前を返す。 */
export function createUniqueId(): string {
	return hooks.useState(() => `ruvo-solid-${nextId++}`)[0];
}

/** 配列の要素ごとに値を作る。要素が同じでも、読むたびに作り直す。 */
export function mapArray<T, U>(
	list: Accessor<readonly T[] | null | undefined | false>,
	convert: (item: T, index: Accessor<number>) => U,
): Accessor<U[]> {
	return () => (list() || []).map((item, index) => convert(item, () => index));
}

/** 配列の位置ごとに値を作る。 */
export function indexArray<T, U>(
	list: Accessor<readonly T[] | null | undefined | false>,
	convert: (item: Accessor<T>, index: number) => U,
): Accessor<U[]> {
	return () => (list() || []).map((item, index) => convert(() => item, index));
}

type ResourceState = "unresolved" | "pending" | "ready" | "refreshing" | "errored";

export type Resource<T> = Accessor<T | undefined> & {
	readonly loading: boolean;
	readonly error: unknown;
	readonly latest: T | undefined;
	readonly state: ResourceState;
};

/**
 * 非同期に値を読む。`source` が `false`、`null`、`undefined` の間は読まない。
 * 読み込み中に `Suspense` の代わりの表示にはしないので、`loading` を調べる。
 */
export function createResource<T>(
	first: any,
	second?: any,
	third?: { initialValue?: T },
): [Resource<T>, { mutate: (value: T) => T; refetch: () => void }] {
	const hasSource = typeof second === "function";
	const fetcher = hasSource ? second : first;
	const options = (hasSource ? third : second) as { initialValue?: T } | undefined;
	const source = hasSource ? (typeof first === "function" ? first() : first) : true;
	const [result, setResult] = hooks.useState<{ value?: T; error?: unknown; state: ResourceState }>(
		() => options && "initialValue" in options
			? { value: options.initialValue, state: "ready" }
			: { state: "unresolved" },
	);
	const [version, setVersion] = hooks.useState(0);
	const latest = hooks.useRef(result);

	latest.current = result;

	hooks.useEffect(() => {
		if (source === false || source === null || source === undefined) {
			return;
		}

		let isCurrent = true;
		const value = latest.current.value;

		setResult({ value, state: value === undefined ? "pending" : "refreshing" });
		new Promise<T>((resolve) => resolve(untracked(() => fetcher(source, { value, refetching: version > 0 })))).then(
			(next) => {
				if (isCurrent) {
					setResult({ value: next, state: "ready" });
				}
			},
			(error) => {
				if (isCurrent) {
					setResult({ error, state: "errored" });
				}
			},
		);

		return () => {
			isCurrent = false;
		};
	}, [source, version]);

	const read = (() => latest.current.value) as Resource<T>;

	Object.defineProperties(read, {
		loading: { get: () => latest.current.state === "pending" || latest.current.state === "refreshing" },
		error: { get: () => latest.current.error },
		latest: { get: () => latest.current.value },
		state: { get: () => latest.current.state },
	});

	return [
		read,
		{
			mutate: (value) => {
				setResult({ value, state: "ready" });

				return value;
			},
			refetch: () => setVersion((count) => count + 1),
		},
	];
}

/** 子の例外を受け止める。`fallback` は要素か、例外と作り直す関数を受け取る関数。 */
export function ErrorBoundary(props: {
	fallback: Child | ((error: unknown, reset: () => void) => Child);
	children?: Child;
}): Child {
	const { fallback, children: content } = props;

	return jsx(Boundary as never, {
		fallback: (error: unknown, reset: () => void) =>
			typeof fallback === "function" ? fallback(error, reset) : fallback,
		children: content,
	});
}
