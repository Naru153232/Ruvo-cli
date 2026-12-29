// 一覧の行を横へ引くと、後ろから操作のボタンが出る部品。
// OS の同じ操作は OS の表の行にしか付けられないので、どの環境でも Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { onAppEvent } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type {
	AccessibilityAction, AccessibilityActionEvent, Child, ClickEvent, Component, ElementProps,
	LayoutEvent, VNode,
} from "ruvo/jsx-runtime";
import { PanResponder } from "ruvo/pan-responder";
import { useEffect, useRef, useState } from "ruvo/state";

export type SwipeAction = {
	label: string;
	onPress: () => void;
	/** 文字の上に出す絵柄。 */
	icon?: Child;
	/** ボタンの色。省略すると、`destructive` は赤、ほかは灰色。 */
	color?: string;
	/** 削除など、元に戻せない操作。 */
	destructive?: boolean;
};

export type SwipeActionsProps = ElementProps["view"] & {
	/** 右へ引くと左に出る操作。左から順に並べる。 */
	leading?: readonly SwipeAction[];
	/** 左へ引くと右に出る操作。左から順に並べる。 */
	trailing?: readonly SwipeAction[];
	/** 大きく引いて離すと、端の操作をすぐに行う。省略すると `true`。 */
	fullSwipe?: boolean;
	/** ボタン一つの幅(px)。省略すると 80。 */
	actionWidth?: number;
	/** 開いたときと閉じたときに呼ぶ。 */
	onOpenChange?: (side: "leading" | "trailing" | null) => void;
} & Parts<"side" | "action" | "label" | "content">;

/** 横へこれだけ速く払うと、短くても開く(px/ミリ秒)。 */
const FLICK = 0.4;
/** この距離(px)を超えるまでは押す操作とみなす。Engine がスクロールを始める距離と合わせる。 */
const SLOP = 8;
/** 行の幅のこの割合まで引くと、端の操作を行う。 */
const FULL = 0.6;

/** 開いている行を閉じる処理。同時に開くのは一行だけにする。 */
let closeOpened: (() => void) | null = null;

/** 引いた量を、ボタンのない側へは動かさず、ボタンの幅より先は重くする。 */
export function resist(offset: number, left: number, right: number, full: boolean): number {
	const limit = offset > 0 ? left : right;
	const size = Math.abs(offset);

	if (limit === 0) {
		return 0;
	}

	return Math.sign(offset) * (full || size <= limit ? size : limit + (size - limit) * 0.2);
}

/** 横へ引くと操作のボタンを出す。子には一行分の中身を渡す。 */
export const SwipeActions: Component<SwipeActionsProps> = (props) => {
	const {
		leading = [], trailing = [], fullSwipe = true, actionWidth = 80, onOpenChange,
		accessibilityActions = [], onAccessibilityAction, onLayout, class: given, className,
		children, disabled, ...rest
	} = props;
	const [offset, setOffset] = useState(0);
	const [held, setHeld] = useState(false);
	const width = useRef(0);
	/** 引き始めたときの位置。 */
	const start = useRef(0);
	const left = leading.length * actionWidth;
	const right = trailing.length * actionWidth;

	/** 開いた位置か閉じた位置で止める。 */
	const settle = (next: number): void => {
		const side = next > 0 ? "leading" : next < 0 ? "trailing" : null;
		const before = start.current > 0 ? "leading" : start.current < 0 ? "trailing" : null;

		setHeld(false);
		setOffset(next);
		start.current = next;

		if (side === null) {
			if (closeOpened === close) {
				closeOpened = null;
			}
		} else {
			if (closeOpened !== close) {
				closeOpened?.();
			}

			closeOpened = close;
		}

		if (side !== before) {
			onOpenChange?.(side);
		}
	};

	/** 描き直しても同じ関数で閉じられるようにする。 */
	const close = useRef(() => latest.current.settle(0)).current;

	const run = (action: SwipeAction): void => {
		settle(0);
		action.onPress();
	};

	/** 今の指定で止まれる位置。無効になったときと、操作がなくなった側は閉じる。 */
	const fit = (at: number): number => disabled || at === 0 ? 0 : at > 0 ? left : -right;

	const release = (dx: number, velocity: number): void => {
		// 引いている途中で無効になったら、何も行わずに閉じる。
		if (disabled) {
			settle(0);
			return;
		}

		const at = start.current + dx;
		const actions = at > 0 ? leading : trailing;
		const open = at > 0 ? left : right;
		const edge = at > 0 ? actions[0] : actions[actions.length - 1];

		if (fullSwipe && edge && width.current > 0 && Math.abs(at) > width.current * FULL) {
			run(edge);
			return;
		}

		const outward = Math.sign(at) * velocity;
		const opens = open > 0 && (outward > FLICK || (outward > -FLICK && Math.abs(at) > open / 2));

		settle(opens ? Math.sign(at) * open : 0);
	};

	const latest = useRef({ left, right, fullSwipe, disabled, settle, release });

	latest.current = { left, right, fullSwipe, disabled, settle, release };

	// 開いた後に無効になるか、操作の数や幅が変わったら、今の指定の位置へ動かす。
	useEffect(() => {
		const next = fit(start.current);

		if (!held && next !== start.current) {
			settle(next);
		}
	}, [disabled, left, right, held]);

	useEffect(() => () => {
		if (closeOpened === close) {
			closeOpened = null;
		}
	}, []);

	const pan = useRef(PanResponder.create({
		// 縦へのスクロールと、ボタンのない側への動きは受け持たない。
		onMoveShouldSetPanResponderCapture: (_, { dx, dy }) => {
			const now = latest.current;
			const next = start.current + dx;

			// 押すときの指の小さな揺れで、行や中のボタンを取り上げない。
			return !now.disabled && Math.hypot(dx, dy) > SLOP && Math.abs(dx) > Math.abs(dy) * 1.5
				&& (next > 0 ? now.left : now.right) > 0;
		},
		onPanResponderGrant: () => setHeld(true),
		onPanResponderMove: (_, { dx }) => {
			const now = latest.current;

			setOffset(resist(start.current + dx, now.left, now.right, now.fullSwipe));
		},
		onPanResponderRelease: (_, { dx, vx }) => latest.current.release(dx, vx),
		onPanResponderTerminate: () => latest.current.settle(start.current),
		onPanResponderTerminationRequest: () => false,
	})).current;

	// OS の一覧と同じく、開いている行の外に触れたら閉じる。
	useEffect(() => {
		if (offset === 0) {
			return;
		}

		return onAppEvent("touchstart", (path: { props: object }[]) => {
			const inside = path.some(({ props: { onMoveShouldSetResponderCapture: own } }: any) =>
				own === pan.panHandlers.onMoveShouldSetResponderCapture);

			if (!inside) {
				close();
			}
		});
	}, [offset === 0]);

	/** 片側のボタンの並び。出ている幅に合わせて、同じ幅ずつ広げる。 */
	const side = (name: "leading" | "trailing", actions: readonly SwipeAction[]): VNode | null => {
		const open = name === "leading" ? Math.max(offset, 0) : Math.max(-offset, 0);

		if (actions.length === 0) {
			return null;
		}

		return jsx("view", {
			class: `ruvo-swipe-side ruvo-swipe-${name}${held ? "" : " ruvo-swipe-moving"}`,
			style: { width: `${open}px` },
			// 閉じている間は、読み上げもフォーカスもしない。
			"aria-hidden": open === 0,
			children: actions.map((action, index) => jsx("button", {
				class: action.destructive
					? "ruvo-swipe-action ruvo-swipe-destructive"
					: "ruvo-swipe-action",
				style: action.color === undefined ? undefined : { "background-color": action.color },
				// 引いている途中で無効にすると、ボタンから引き始めた指の動きが届かなくなる。
				disabled: open === 0 && !held,
				onPress: (event: ClickEvent) => {
					event.stopPropagation();
					run(action);
				},
				children: [action.icon ?? null, jsx("text", {
					class: "ruvo-swipe-label", children: action.label,
				})],
			}, index)),
		});
	};

	// 引けない人のために、同じ操作を支援技術の操作としても出す。
	const every = [...leading, ...trailing];
	const spoken: AccessibilityAction[] = every.map((action, index) => ({
		name: `ruvo-swipe-${index}`, label: action.label,
	}));

	return jsx("view", {
		...rest,
		...pan.panHandlers,
		disabled,
		accessibilityActions: [...accessibilityActions, ...spoken],
		onAccessibilityAction: (event: AccessibilityActionEvent) => {
			const index = spoken.findIndex((item) => item.name === event.nativeEvent.actionName);

			if (index >= 0) {
				run(every[index]!);
			} else {
				onAccessibilityAction?.(event);
			}
		},
		onLayout: (event: LayoutEvent) => {
			width.current = event.width;
			onLayout?.(event);
		},
		class: ["ruvo-swipe", className ?? given].filter(Boolean).join(" "),
		children: [
			side("leading", leading),
			side("trailing", trailing),
			jsx("view", {
				class: held ? "ruvo-swipe-content" : "ruvo-swipe-content ruvo-swipe-moving",
				style: { transform: `translateX(${offset}px)` },
				children: [
					children,
					// 開いている間に中身を押したら、中身の操作はせずに閉じる。
					offset !== 0 && !held
						? jsx("view", {
							class: "ruvo-swipe-cover",
							"aria-hidden": true,
							onPress: (event: ClickEvent) => {
								event.stopPropagation();
								close();
							},
						})
						: null,
				],
			}),
		],
	});
};

withParts(SwipeActions, {
	side: "ruvo-swipe-side",
	action: "ruvo-swipe-action",
	label: "ruvo-swipe-label",
	content: "ruvo-swipe-content",
});
