// 画面の下から出る、指で引いて高さを変えられる面。開閉の状態はアプリが持つ。
// 中身も Ruvo が描くので、どの OS でも同じに動く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type {
	ClickEvent, Component, ElementProps, KeyEvent, LayoutEvent, ScrollEvent,
} from "ruvo/jsx-runtime";
import { PanResponder } from "ruvo/pan-responder";
import type { PanResponderGestureState } from "ruvo/pan-responder";
import { styleText } from "ruvo/props";
import { useEffect, useRef, useState } from "ruvo/state";
import { useLingering } from "ruvo/timer";

/** 止まる高さ。`auto` は中身の高さ、1 以下の数は画面の高さに対する割合、大きい数は px。 */
export type SheetDetent = "auto" | "half" | "full" | number;

export type BottomSheetProps = Omit<ElementProps["view"], "onPress" | "onClick"> & {
	visible: boolean;
	/** 下へ引く、背景を押す、Escape か戻る操作をすると呼ぶ。閉じるのはアプリが行う。 */
	onClose?: () => void;
	/** 表示したときに呼ぶ。 */
	onShow?: () => void;
	/** 閉じる動きが終わって、表示をやめたときに呼ぶ。 */
	onDismiss?: () => void;
	/** 止まる高さ。省略すると `["auto"]`。 */
	detents?: readonly SheetDetent[];
	/** 開いたときの高さの番号。省略すると 0。 */
	initialDetent?: number;
	/** 止まる高さが変わったときに、`detents` の番号を受け取る。 */
	onDetentChange?: (index: number) => void;
	/** 上端のつまみ。省略すると `true`。 */
	handle?: boolean;
	/** `false` で、引いても背景を押しても閉じない。 */
	dismissible?: boolean;
	/** `false` で背景を暗くせず、後ろの画面も操作できるようにする。 */
	backdrop?: boolean;
} & Parts<"overlay" | "grip" | "handle" | "body" | "content">;

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-bottom-sheet` と合わせる。 */
const CLOSING = 250;
/** 離したときの速さで、この時間(ミリ秒)だけ先の位置を目標にする。 */
const FLING = 180;
/** この距離(px)を超えるまでは押す操作とみなす。Engine がスクロールを始める距離と合わせる。 */
const SLOP = 8;
/** 面の上端と画面の上端の間に残す幅。 */
const TOP = 12;

/** 止まる高さを px にする。中身の高さが分からない間、`auto` は 0 にする。 */
export function detentHeight(detent: SheetDetent, content: number, full: number): number {
	const height = detent === "auto"
		? content
		: detent === "half"
			? full / 2
			: detent === "full" ? full : detent <= 1 ? detent * full : detent;

	return Math.min(Math.max(height, 0), full);
}

/** 離した位置と速さから、止まる高さの番号を選ぶ。閉じるなら -1。 */
export function settle(
	heights: readonly number[], height: number, velocity: number, dismissible: boolean,
): number {
	const target = height - velocity * FLING;
	const lowest = Math.min(...heights);
	let nearest = 0;

	if (dismissible && target < lowest / 2) {
		return -1;
	}

	heights.forEach((item, index) => {
		if (Math.abs(item - target) < Math.abs(heights[nearest]! - target)) {
			nearest = index;
		}
	});

	return nearest;
}

/** 下から出して、引いて高さを変えるか閉じる。 */
export const BottomSheet: Component<BottomSheetProps> = (props) => {
	const {
		visible, onClose, detents = ["auto"], initialDetent = 0, onDetentChange, handle = true,
		dismissible = true, backdrop = true, onShow, onDismiss, class: given, className, style, children, ...rest
	} = props;
	const viewport = useViewport();
	const shown = useLingering(visible, CLOSING);
	const events = useRef({ onShow, onDismiss });

	events.current = { onShow, onDismiss };

	useEffect(() => {
		if (!shown) {
			return;
		}

		events.current.onShow?.();

		return () => events.current.onDismiss?.();
	}, [shown]);

	const [index, setIndex] = useState(initialDetent);
	/** 指で動かしている間の高さ。 */
	const [held, setHeld] = useState<number | null>(null);
	const [content, setContent] = useState(0);
	const [chrome, setChrome] = useState(0);
	/** 中身をスクロールした長さ。上端にあるときだけ、中身の上からも引ける。 */
	const scrolled = useRef(0);

	const full = Math.max(viewport.height - viewport.safeArea.top - TOP, 0);
	const heights = (detents.length > 0 ? detents : (["auto"] as const)).map((detent) =>
		detentHeight(detent, content > 0 ? content + chrome : 0, full));
	const at = Math.min(Math.max(index, 0), heights.length - 1);
	const resting = heights[at]!;
	const tallest = Math.max(...heights);
	const lowest = Math.min(...heights);

	useEffect(() => {
		if (visible) {
			setIndex(initialDetent);
			setHeld(null);
			scrolled.current = 0;
		}
	}, [visible]);

	/** 引いた量から高さを決める。端より先は、少しだけ付いてくる。 */
	const drag = (dy: number): number => {
		const next = resting - dy;

		if (next > tallest) {
			return tallest + (next - tallest) * 0.2;
		}

		return next < lowest && !dismissible ? lowest - (lowest - next) * 0.2 : next;
	};

	const release = (dy: number, velocity: number): void => {
		// 引いている途中でアプリが閉じたら、閉じる通知も高さの変更もしない。
		if (!visible) {
			setHeld(null);
			return;
		}

		const next = settle(heights, drag(dy), velocity, dismissible);

		setHeld(null);

		if (next < 0) {
			onClose?.();
		} else if (next !== at) {
			setIndex(next);
			onDetentChange?.(next);
		}
	};

	/** 中身のスクロールではなく、面を動かす操作か。 */
	const takes = ({ dx, dy }: PanResponderGestureState): boolean => {
		// 押すときの指の小さな揺れで、中のボタンを取り上げない。
		if (Math.hypot(dx, dy) <= SLOP || Math.abs(dy) <= Math.abs(dx)) {
			return false;
		}

		// 低い位置では先に面を広げ、上端まで戻った中身を下へ引いたら面を下げる。
		return dy < 0 ? resting < tallest : scrolled.current <= 0;
	};

	// 認識の途中で描き直しても、最新の高さで判断する。
	const latest = useRef({ takes, drag, release });

	latest.current = { takes, drag, release };

	const pan = useRef(PanResponder.create({
		onMoveShouldSetPanResponderCapture: (_, gesture) => latest.current.takes(gesture),
		onPanResponderMove: (_, { dy }) => setHeld(latest.current.drag(dy)),
		onPanResponderRelease: (_, { dy, vy }) => latest.current.release(dy, vy),
		onPanResponderTerminate: () => setHeld(null),
	})).current;
	const grip = useRef(PanResponder.create({
		onStartShouldSetPanResponder: () => true,
		onPanResponderMove: (_, { dy }) => setHeld(latest.current.drag(dy)),
		onPanResponderRelease: (_, { dy, vy }) => latest.current.release(dy, vy),
		onPanResponderTerminate: () => setHeld(null),
		onPanResponderTerminationRequest: () => false,
	})).current;

	if (!shown) {
		return null;
	}

	const closing = !visible;
	// 閉じるときは、指が残っていても閉じる動きを見せる。
	const pulled = closing ? null : held;
	const height = pulled ?? resting;
	const own: Record<string, string> = { "max-height": `${full}px` };

	// 中身の高さが分かるまでは、中身に合わせて置く。
	if (height > 0) {
		own.height = `${Math.max(height, lowest)}px`;
	}

	if (closing) {
		own.transform = "translateY(100%)";
	} else if (height > 0 && height < lowest) {
		own.transform = `translateY(${lowest - height}px)`;
	}

	if (pulled !== null) {
		own.transition = "none";
	}

	const panel = jsx("view", {
		role: "dialog",
		...rest,
		...pan.panHandlers,
		class: ["ruvo-bottom-sheet", className ?? given].filter(Boolean).join(" "),
		style: [styleText(own), styleText(style)].filter(Boolean).join("; "),
		// 面の上の操作が、背景を押したことにならないようにする。
		onPress: (event: ClickEvent) => event.stopPropagation(),
		pointerEvents: closing ? "none" : rest.pointerEvents,
		children: [
			handle
				? jsx("view", {
					class: "ruvo-bottom-sheet-grip",
					...grip.panHandlers,
					onLayout: (event: LayoutEvent) => setChrome(event.height),
					children: jsx("view", { class: "ruvo-bottom-sheet-handle" }),
				})
				: null,
			jsx("view", {
				class: "ruvo-bottom-sheet-body",
				onScroll: (event: ScrollEvent) => {
					scrolled.current = event.top;
				},
				children: jsx("view", {
					class: "ruvo-bottom-sheet-content",
					onLayout: (event: LayoutEvent) => setContent(event.height),
					children,
				}),
			}),
		],
	});
	const close = (): void => {
		if (dismissible) {
			onClose?.();
		}
	};

	if (!backdrop) {
		return jsx("view", {
			class: "ruvo-overlay ruvo-bottom-sheet-overlay ruvo-bottom-sheet-clear",
			pointerEvents: "box-none",
			children: panel,
		});
	}

	return jsx("view", {
		class: closing
			? "ruvo-overlay ruvo-bottom-sheet-overlay ruvo-leaving"
			: "ruvo-overlay ruvo-bottom-sheet-overlay",
		// 閉じない場合も、戻る操作は受け取って後ろの画面へ渡さない。
		ruvoBack: closing ? undefined : true,
		"data-ruvo-modal": closing ? undefined : true,
		pointerEvents: closing ? "none" : undefined,
		onPress: (event: ClickEvent) => {
			// この面を中に持つ押せる要素が、背景の操作を受け取らないようにする。
			event.stopPropagation();
			close();
		},
		onKeyDown: (event: KeyEvent) => {
			if (event.key === "Escape" || event.key === "GoBack") {
				event.preventDefault();
				event.stopPropagation();
				close();
			}
		},
		children: panel,
	});
};

withParts(BottomSheet, {
	overlay: "ruvo-bottom-sheet-overlay",
	grip: "ruvo-bottom-sheet-grip",
	handle: "ruvo-bottom-sheet-handle",
	body: "ruvo-bottom-sheet-body",
	content: "ruvo-bottom-sheet-content",
});
