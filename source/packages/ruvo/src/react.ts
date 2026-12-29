// npm の部品が `react` から読む名前を、Ruvo の機能で用意する。React の実装は含まない。
// 対象はアイコンのように SVG とフックだけで作られた部品で、DOM とクラスの部品は動かない。
import { message } from "ruvo/messages";
import { createElement as createNode, Fragment, jsx, memo, Suspense } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, Key, Style, VNode } from "ruvo/jsx-runtime";
import * as hooks from "ruvo/state";
import { lazy } from "ruvo/suspense";
import type { Context as RuvoContext } from "ruvo/state";

export { Fragment, jsx, jsxs, Suspense } from "ruvo/jsx-runtime";
export { lazy, memo };
export type { Key } from "ruvo/jsx-runtime";
export {
	useCallback,
	useContext,
	useEffect,
	useLayoutEffect,
	useMemo,
	useReducer,
	useRef,
	useState,
} from "ruvo/state";

// 部品の型定義が参照する名前。DOM の要素を指す型引数は使わない。
export type ReactNode = Child;
export type MutableRefObject<T> = { current: T };
export type ReactElement = VNode;
export type ComponentType<P = {}> = Component<P>;
export type FunctionComponent<P = {}> = Component<P>;
export type FC<P = {}> = Component<P>;
export type ForwardRefExoticComponent<P> = Component<P> & { displayName?: string };
export type ElementType<P = any> = string | Component<P>;
export type Ref<T> = { current: T | null } | ((value: T | null) => void) | null;
export type ForwardedRef<T> = Ref<T>;
export type RefObject<T> = { current: T };
export type RefAttributes<T> = { key?: Key; ref?: Ref<T> };
export type PropsWithChildren<P = {}> = P & { children?: Child };
export type PropsWithoutRef<P> = Omit<P, "ref">;
export type CSSProperties = Exclude<Style, string>;
export type SVGAttributes<T> = ElementProps["svg"] & { ref?: Ref<T> };
export type SVGProps<T> = SVGAttributes<T>;
export type HTMLAttributes<T> = ElementProps["view"] & { ref?: Ref<T> };
export type ComponentProps<T> = T extends Component<infer P> ? P
	: T extends keyof ElementProps ? ElementProps[T] : any;
export type ComponentPropsWithoutRef<T> = ComponentProps<T>;

/** `Consumer` は、読んだ値を子の関数に渡す。 */
export type Context<T> = RuvoContext<T> & {
	Consumer: Component<{ children: (value: T) => Child }>;
	displayName?: string;
};

/** 要素を作る。`ref` が指す DOM の要素はないので、`svg` などの組み込み要素には渡さない。 */
export function createElement(
	type: ElementType,
	props?: Record<string, any> | null,
	...children: unknown[]
): VNode {
	const node = createNode(type, props ?? null, ...(children as Child[]));

	// npm の SVG の部品が渡す `ref` は、DOM の要素を前提にするので渡さない。
	if (type === "svg") {
		delete node.props.ref;
	}

	return node;
}

/** `createElement` の短い名前。Preact 向けの部品が使う。 */
export const h: typeof createElement = createElement;

/** 開発用の変換が呼ぶ `jsx`。位置の情報は使わない。 */
export function jsxDEV(type: VNode["type"], props: Record<string, any>, key?: Key): VNode {
	return jsx(type, props, key);
}

/** `ref` を 2 番目の引数で受け取る部品を作る。 */
export function forwardRef<T, P = {}>(
	render: (props: P, ref: Ref<T>) => Child,
): ForwardRefExoticComponent<P & RefAttributes<T>> {
	return (props: P & RefAttributes<T>) => {
		const { ref = null, ...rest } = props as unknown as { ref?: Ref<T> };

		return render(rest as unknown as P, ref);
	};
}

/** 部品の間で値を届ける入れ物を作る。 */
export function createContext<T>(defaultValue: T): Context<T> {
	const context = hooks.createContext(defaultValue) as Context<T>;

	context.Consumer = (props) => props.children(hooks.useContext(context));

	return context;
}

/**
 * Ruvo の外で持つ値を読み、変わったら描き直す。`getSnapshot` は、値が同じ間は同じものを返す。
 * サーバーでの描画はないので、3 番目の引数は使わない。
 */
export function useSyncExternalStore<T>(
	subscribe: (notify: () => void) => () => void,
	getSnapshot: () => T,
	_getServerSnapshot?: () => T,
): T {
	const value = getSnapshot();
	const [latest] = hooks.useState(() => ({ value, getSnapshot }));
	const [, setVersion] = hooks.useState(0);

	latest.value = value;
	latest.getSnapshot = getSnapshot;

	hooks.useEffect(() => {
		/** 前に読んだ値と違うときだけ描き直す。 */
		const check = () => {
			if (!Object.is(latest.value, latest.getSnapshot())) {
				latest.value = latest.getSnapshot();
				setVersion((version) => version + 1);
			}
		};
		const unsubscribe = subscribe(check);

		// 描画から購読までの間の変更を拾う。
		check();

		return unsubscribe;
	}, [subscribe]);

	return value;
}

/** 親が `ref` で呼べる操作を、子が決める。どの部品の useEffect よりも先に渡す。 */
export function useImperativeHandle<T>(
	ref: Ref<T> | undefined,
	create: () => T,
	dependencies?: readonly unknown[],
): void {
	hooks.useLayoutEffect(() => {
		if (!ref) {
			return;
		}

		const handle = create();

		if (typeof ref === "function") {
			ref(handle);

			return () => ref(null as T);
		}

		ref.current = handle;

		return () => {
			ref.current = null;
		};
	}, dependencies && [ref, ...dependencies]);
}

/** 次に `useId` へ渡す番号。 */
let nextId = 0;

/** 描画をまたいで変わらない、重ならない名前を返す。 */
export function useId(): string {
	return hooks.useState(() => `ruvo-${nextId++}`)[0];
}

/** 要素かを調べる。 */
export function isValidElement(value: unknown): value is VNode {
	return typeof value === "object" && value !== null && "type" in value && "props" in value;
}

/** 属性と子を差し替えた要素を作る。 */
export function cloneElement(
	node: VNode,
	props?: Record<string, any> | null,
	...children: unknown[]
): VNode {
	return createElement(node.type, { key: node.key, ...node.props, ...props }, ...children);
}

/** 子を、空のものを除いた一列の配列にする。 */
export function toChildArray(children: Child): Child[] {
	if (Array.isArray(children)) {
		return children.flatMap((child) => toChildArray(child));
	}

	return children === null || children === undefined || typeof children === "boolean"
		? []
		: [children];
}

/** 子を順に渡して呼ぶ。React と同じく、入れ子の中も含めて null と真偽値も数え、null として渡す。 */
function mapChildren<T>(children: Child, convert: (child: Child, index: number) => T): T[] {
	// 子が一つもないときだけは、null を子として数えない。
	if (children === null || children === undefined) {
		return [];
	}

	const list = (Array.isArray(children) ? children : [children]).flat(Infinity as 1) as Child[];

	return list.map((child, index) =>
		convert(child === undefined || typeof child === "boolean" ? null : child, index));
}

/** 子の一覧を扱う関数。 */
export const Children = {
	toArray: toChildArray,
	count: (children: Child): number => mapChildren(children, () => null).length,
	forEach: (children: Child, visit: (child: Child, index: number) => void): void =>
		void mapChildren(children, visit),
	map: <T>(children: Child, convert: (child: Child, index: number) => T): T[] =>
		mapChildren(children, convert).flatMap((item, index) => {
			if (item === null || item === undefined) {
				return [];
			}

			// 空の結果を除いてもほかの子の state がずれないよう、元の位置を key にする。
			return [isValidElement(item) && item.key === null ? { ...item, key: `.${index}` } : item];
		}),
	only: (children: Child): Child => {
		if (!isValidElement(children)) {
			throw new Error(message("react.only"));
		}

		return children;
	},
};

/** `import React from "react"` で受け取る値。 */
const React = {
	Children,
	Fragment,
	Suspense,
	cloneElement,
	createContext,
	createElement,
	forwardRef,
	isValidElement,
	lazy,
	memo,
	useCallback: hooks.useCallback,
	useContext: hooks.useContext,
	useEffect: hooks.useEffect,
	useId,
	useImperativeHandle,
	useLayoutEffect: hooks.useLayoutEffect,
	useMemo: hooks.useMemo,
	useReducer: hooks.useReducer,
	useRef: hooks.useRef,
	useState: hooks.useState,
	useSyncExternalStore,
};

export default React;
