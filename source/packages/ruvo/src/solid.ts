// npm の部品が `solid-js` と `solid-js/web` から読む名前を、Ruvo の機能で用意する。
// Solid の実装は含まない。部品は状態が変わるたびに評価し直すので、対象はアイコンのような
// 表示だけの部品に限る。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component as RuvoComponent, ElementProps, VNode } from "ruvo/jsx-runtime";
import { untracked } from "ruvo/reactive";
import * as hooks from "ruvo/state";
import type { Context } from "ruvo/state";

export { Fragment } from "ruvo/jsx-runtime";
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
