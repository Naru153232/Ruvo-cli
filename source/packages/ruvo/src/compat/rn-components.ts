// ruvo/rn-components。React Native の基本の部品を、Ruvo の要素にする。
import { Button } from "ruvo/core";
import { Image as RuvoImage, ImageBackground as RuvoImageBackground } from "ruvo/image";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, ElementHandle, VNode } from "ruvo/jsx-runtime";
import {
	KeyboardAvoidingView as RuvoKeyboardAvoidingView,
	SafeAreaView as RuvoSafeAreaView,
	shareRef,
} from "ruvo/layout";
import { Pressable as RuvoPressable } from "ruvo/pressable";
import type { PressableState } from "ruvo/pressable";
import { focused } from "ruvo/rn-api";
import { toStyle } from "ruvo/rn-style";
import type { StyleProp } from "ruvo/rn-style";
import { useMemo, useRef } from "ruvo/state";
import { TouchableHighlight as Highlight, TouchableOpacity as Opacity } from "ruvo/touchable";

export { Button };
export { PanResponder } from "ruvo/pan-responder";

type Props = Record<string, any>;

/** 通知の関数の引数に型が付くようにする。付かないと、アプリの型検査が暗黙の any で止まる。 */
type Events<Names extends string> = { [Name in Names]?: (event: any) => void };

type PressEvents = Events<"onPress" | "onLongPress" | "onPressIn" | "onPressOut" | "onLayout">;

export type ViewProps = Props & PressEvents;
export type TextProps = Props & PressEvents;
export type TextInputProps = Props
	& Events<"onChange" | "onSubmitEditing" | "onEndEditing" | "onKeyPress" | "onFocus" | "onBlur" | "onLayout">
	& { onChangeText?: (text: string) => void };
export type ImageProps = Props & Events<"onLoad" | "onError" | "onLayout">;
export type PressableProps = Props & PressEvents & {
	style?: StyleProp | ((state: PressableState) => StyleProp);
	children?: Child | ((state: PressableState) => Child);
};

/** `useRef<View>(null)` のように、部品の名前を `ref` の型にも使えるようにする。 */
export type View = ElementHandle;
export type Text = ElementHandle;
export type TextInput = ElementHandle;

/** React Native の View は、絶対配置の子の基準になる。 */
const BOX = { position: "relative" };

/** 箱の style。利用者の指定が勝つ。 */
function box(style: unknown) {
	return toStyle(typeof style === "string" ? style : [BOX, style]);
}

export function View(props: ViewProps): VNode {
	return jsx("view", { ...props, style: box(props.style) });
}

export function Text(props: TextProps): VNode {
	return jsx("text", { ...props, style: toStyle(props.style) });
}

/** 枠も余白もない入力欄。 */
const PLAIN = {
	width: "auto", padding: 0, border: "0 none", borderRadius: 0, backgroundColor: "transparent",
	color: "inherit",
};

export function TextInput(props: TextInputProps): VNode {
	const { style, multiline, numberOfLines, blurOnSubmit, onFocus, onBlur, ref, ...rest } = props;
	const own = useRef<{ element: any }>({ element: null });
	const attach = useMemo(() => shareRef(own.current, ref), [ref]);

	return jsx(multiline ? "textarea" : "input", {
		...rest,
		...(multiline && numberOfLines !== undefined ? { rows: numberOfLines } : {}),
		...(blurOnSubmit ? { submitBehavior: "blurAndSubmit" } : {}),
		ref: attach,
		style: toStyle([PLAIN, style]),
		onFocus: (event: unknown) => {
			focused.blur = () => own.current.element?.blur();
			onFocus?.(event);
		},
		onBlur: (event: unknown) => {
			focused.blur = null;
			onBlur?.(event);
		},
	});
}

/** React Native の `source` は配列でも書ける。最初の画像を使う。 */
function imageProps(props: Props): Props {
	const { source, style, resizeMode, onLoad } = props;

	return {
		...props,
		source: Array.isArray(source) ? source[0] : source,
		style: toStyle(style),
		resizeMode: resizeMode === "repeat" ? undefined : resizeMode ?? "cover",
		onLoad: onLoad && (({ width, height }: { width: number; height: number }) =>
			onLoad({ width, height, nativeEvent: { source: { width, height } } })),
	};
}

export function Image(props: ImageProps): VNode {
	return jsx(RuvoImage, imageProps(props) as any);
}

export function ImageBackground(props: ImageProps): VNode {
	return jsx(RuvoImageBackground, {
		...imageProps(props),
		style: box(props.style),
		imageStyle: toStyle(props.imageStyle),
	} as any);
}

export function Pressable(props: PressableProps): VNode {
	const style: any = props.style;

	return jsx(RuvoPressable, {
		...props,
		style: typeof style === "function" ? (state: unknown) => box(style(state)) : box(style),
	} as any);
}

export function TouchableOpacity(props: ViewProps): VNode {
	return jsx(Opacity, { ...props, style: box(props.style) } as any);
}

export function TouchableHighlight(props: ViewProps): VNode {
	return jsx(Highlight, { ...props, style: box(props.style) } as any);
}

/** 箱を作らず、子に押す操作を足す。 */
export function TouchableWithoutFeedback(props: ViewProps): Child {
	const child = Array.isArray(props.children) ? props.children[0] : props.children;

	if (!child || typeof child !== "object") {
		return child ?? null;
	}

	const added: Props = {};

	for (const name of ["onPress", "onLongPress", "onPressIn", "onPressOut", "disabled", "hitSlop", "testID"]) {
		if (props[name] !== undefined) {
			added[name] = props[name];
		}
	}

	return { ...(child as VNode), props: { ...(child as VNode).props, ...added } };
}

/** 波紋の表示はなく、`TouchableWithoutFeedback` と同じに動く。 */
export const TouchableNativeFeedback = TouchableWithoutFeedback;

export function SafeAreaView(props: ViewProps): VNode {
	return jsx(RuvoSafeAreaView, { ...props, style: box(props.style) } as any);
}

export function KeyboardAvoidingView(props: ViewProps): VNode {
	return jsx(RuvoKeyboardAvoidingView, { ...props, style: box(props.style) } as any);
}
