// 画面を描くための基本 API。SDK は特定の JS エンジン、DOM、Node に依存しない。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps, JSX } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";

export { __ruvoStart, getViewport, onAppEvent, render, useViewport } from "ruvo/app";
export { createElement, ErrorBoundary, Fragment, memo, Suspense } from "ruvo/jsx-runtime";
/** 部品の戻り値の型。JSX で書いた画面の 1 要素。 */
export type JSXElement = JSX.Element;
// React で使う名前の型。どれも型だけで、実行時の import は増えない。
export type {
	ComponentProps,
	ComponentType,
	CSSProperties,
	FC,
	FunctionComponent,
	MutableRefObject,
	PropsWithChildren,
	ReactNode,
	Ref,
	RefObject,
} from "ruvo/react";
export type { SvgProps } from "ruvo/jsx-runtime";

/** 基本の部品の属性。自分の部品で同じ属性を受け取るときに使う。 */
export type ViewProps = ElementProps["view"];
export type TextProps = ElementProps["text"];
export type ButtonProps = ElementProps["button"] & {
	/** ボタンの文字。`children` があれば `children` を使う。 */
	title?: string;
	/** 背景の色。文字は白になる。`style` があれば `style` が勝つ。 */
	color?: string;
};
export type InputProps = ElementProps["input"];
export type TextAreaProps = ElementProps["textarea"];
export type { ImageBackgroundProps, ImageProps, ImageResizeMode } from "ruvo/image";
export type ScrollViewProps = ViewProps & { horizontal?: boolean };
export type {
	Child,
	ClickEvent,
	Component,
	AccessibilityAction,
	AccessibilityActionEvent,
	AccessibilityRole,
	AnimationEvent,
	ElementHandle,
	ElementRef,
	EdgeInsets,
	ErrorBoundaryProps,
	FocusEvent,
	GestureEvent,
	InputEvent,
	Key,
	KeyEvent,
	LayoutEvent,
	MotionEndEvent,
	NativePressEvent,
	PointerEvent,
	ResponderProps,
	Role,
	ScrollEvent,
	SelectionEvent,
	Style,
	SuspenseProps,
	TransitionEvent,
	VNode,
} from "ruvo/jsx-runtime";
export type { AppEvent, Fold, Insets, State, Viewport } from "ruvo/runtime";
export { batch } from "ruvo/runtime";
export { computed } from "ruvo/state";
export type { Computed } from "ruvo/reactive";
export {
	createContext,
	effect,
	state,
	useCallback,
	useContext,
	useEffect,
	useMemo,
	useReducer,
	useRef,
	useState,
} from "ruvo/state";
export type { Context } from "ruvo/state";

/** Engine が描く要素。コンポーネントとして使う。 */
/** 子要素を並べる箱。`div` に当たる。 */
export const View = "view" as unknown as Component<ElementProps["view"]>;
/** 文字を表示する。 */
export const Text = "text" as unknown as Component<ElementProps["text"]>;
/** 押せる部品。`onPress` を受け取る。 */
export const Button: Component<ButtonProps> = ({ title, color, ...props }) => {
	const colors = color && `background-color: ${color}; color: #ffffff`;

	return jsx("button", {
		...props,
		...(colors && { style: [colors, styleText(props.style)].filter(Boolean).join("; ") }),
		children: props.children ?? title,
	});
};
// iOS の `Toolbar` が、OS の帯に置けるボタンと見分ける。
Object.assign(Button, { $$bar: "button" });
/** 1行の入力欄。入力は `onChange` の `event.value` で受け取る。 */
export const Input = "input" as unknown as Component<ElementProps["input"]>;
/** 複数行の入力欄。入力は `onChange` の `event.value` で受け取る。 */
export const TextArea = "textarea" as unknown as Component<ElementProps["textarea"]>;
export { Image, ImageBackground } from "ruvo/image";
