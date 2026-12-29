// 押している間などの状態で、見た目と中身を変えられる部品。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, FocusEvent, PointerEvent, Style } from "ruvo/jsx-runtime";
import { useEffect, useRef, useState } from "ruvo/state";

/** 今の操作の状態。 */
export type PressableState = {
	/** 押しているか。指が外れても、離すまでは `true`。 */
	pressed: boolean;
	/** マウスが上にあるか。 */
	hovered: boolean;
	/** フォーカスがあるか。 */
	focused: boolean;
};

export type PressableProps = Omit<ElementProps["view"], "children" | "style"> & {
	/** 中身か、状態から中身を作る関数。 */
	children?: Child | ((state: PressableState) => Child);
	/** スタイルか、状態からスタイルを作る関数。 */
	style?: Style | ((state: PressableState) => Style | undefined);
	/** マウスが乗ってから `onHoverIn` を呼ぶまでの時間(ミリ秒)。省略すると 0。 */
	delayHoverIn?: number;
	/** マウスが外れてから `onHoverOut` を呼ぶまでの時間(ミリ秒)。省略すると 0。 */
	delayHoverOut?: number;
};

const IDLE: PressableState = { pressed: false, hovered: false, focused: false };

/** 押せる箱。`Button` と違い、初めの見た目がない。 */
export const Pressable: Component<PressableProps> = (props) => {
	const { children, style, delayHoverIn = 0, delayHoverOut = 0, ...rest } = props;
	const [state, setState] = useState(IDLE);
	const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
	// 状態を使わないときは、押すたびに描き直さない。
	const isDynamic = typeof children === "function" || typeof style === "function";
	const shown = rest.disabled ? { ...state, pressed: false } : state;

	useEffect(() => () => clearTimeout(timer.current), []);

	/** 状態を使うときだけ覚える。 */
	function remember(change: Partial<PressableState>): void {
		if (isDynamic) {
			setState((now) => ({ ...now, ...change }));
		}
	}

	/** マウスの出入りを、指定の時間だけ待ってから伝える。続けて出入りしたら前の分は伝えない。 */
	function hover(hovered: boolean, event: PointerEvent): void {
		const listener = hovered ? rest.onHoverIn : rest.onHoverOut;
		const delay = hovered ? delayHoverIn : delayHoverOut;
		const tell = () => {
			remember({ hovered });
			listener?.(event);
		};

		clearTimeout(timer.current);

		if (delay > 0) {
			timer.current = setTimeout(tell, delay);
		} else {
			tell();
		}
	}

	const hears = isDynamic || rest.onHoverIn || rest.onHoverOut;

	return jsx("view", {
		accessible: true,
		focusable: true,
		...rest,
		onPressIn: (event: PointerEvent) => {
			remember({ pressed: true });
			rest.onPressIn?.(event);
		},
		onPressOut: (event: PointerEvent) => {
			remember({ pressed: false });
			rest.onPressOut?.(event);
		},
		onHoverIn: undefined,
		onHoverOut: undefined,
		onPointerEnter: hears
			? (event: PointerEvent) => {
				rest.onPointerEnter?.(event);
				hover(true, event);
			}
			: rest.onPointerEnter,
		onPointerLeave: hears
			? (event: PointerEvent) => {
				rest.onPointerLeave?.(event);
				hover(false, event);
			}
			: rest.onPointerLeave,
		onFocus: (event: FocusEvent) => {
			remember({ focused: true });
			rest.onFocus?.(event);
		},
		onBlur: (event: FocusEvent) => {
			remember({ focused: false });
			rest.onBlur?.(event);
		},
		style: typeof style === "function" ? style(shown) : style,
		children: typeof children === "function" ? children(shown) : children,
	});
};
