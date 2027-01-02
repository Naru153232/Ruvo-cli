// 要素のそばに小さな面を出す部品。吹き出しと、短い説明。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { Platform } from "ruvo/environment";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, ClickEvent, Component, ElementProps, PointerEvent, VNode,
} from "ruvo/jsx-runtime";
import { withoutTabScroll } from "ruvo/layout";
import { anchorBounds, GAP, useAnchor } from "ruvo/menu-layout";
import type { AnchorViewport } from "ruvo/menu-layout";
import { hasDialog, openDialog } from "ruvo/native-dialog";
import { modalEvents } from "ruvo/modal-events";
import { useLayoutEffect, useRef, useState } from "ruvo/state";
import { clock, useDismiss, useExitContent, useExitValue } from "ruvo/timer";

type ViewProps = ElementProps["view"];
type Box = { x: number; y: number; width: number; height: number };

/** 連続した整数の範囲と、数値の前後の文字。 */
export type PopoverWheelColumn = {
	min: number;
	max: number;
	value: number;
	prefix?: string;
	suffix?: string;
};

/** OS の吹き出しに載せる 1〜8 列の輪。 */
export type PopoverWheels = {
	columns: readonly PopoverWheelColumn[];
	width?: number;
	rowHeight?: number;
	padding?: number;
	/** 外側を押して閉じたとき、値が変わっていれば列の順でまとめて受け取る。 */
	onCommit?: (values: number[]) => void;
};

export type PopoverProps = ViewProps & {
	/** 対応端末では OS の輪を使い、ほかの端末だけで content を表示する。 */
	nativeWheels?: PopoverWheels;
	visible: boolean;
	/** 外側を押すか、Escape か戻る操作をすると呼ぶ。閉じるのはアプリが行う。 */
	onClose?: () => void;
	/** 閉じる動きが終わって、面が消えたときに呼ぶ。 */
	onDismiss?: () => void;
	/** 出す面の中身。`children` は、面が指す要素。 */
	content: Child;
	/** 出す側。省略すると、広いほうの上か下。 */
	placement?: Placement;
	/** 指す要素へ向く矢印を出す。省略すると `true`。ガラスの吹き出しにも付く。 */
	arrow?: boolean;
	/** `GlassView` と同じガラスを使う。省略すると iOS だけ有効。`false` で通常の面に戻す。 */
	glass?: boolean | "regular" | "clear";
	/** 面と矢印に足すクラス。SDK の部品が配色をそろえるのに使う。 */
	panelClass?: string;
} & Parts<"overlay" | "panel" | "arrow">;

type Placement = "top" | "bottom" | "left" | "right";

export type TooltipProps = ViewProps & {
	/** 説明の文字。支援技術には、要素の説明として伝わる。 */
	label: string;
	/** マウスを重ねてから出すまでの時間(ミリ秒)。長押しで出すまでの時間にも使う。省略すると 300。 */
	delay?: number;
	placement?: "top" | "bottom";
} & Parts<"bubble">;

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = 150;

/** 最初の配置で矢印もそろえる。実寸を測るために開いた面を動かさない。 */
function callout(box: Box, view: AnchorViewport, placement: Placement | undefined, arrow: boolean) {
	const { left, right, top, bottom, room } = anchorBounds(box, view);
	const isLower = room.top > room.bottom;
	let side = placement ?? (isLower ? "top" : "bottom");

	if (room[side] < 48) {
		// 起点に隠れたりキーボードにかかったりする時は、まず反対側を試す。
		const reverse = { top: "bottom", bottom: "top", left: "right", right: "left" } as const;

		if (room[reverse[side]] > room[side]) {
			side = reverse[side];
		}
		if (room[side] < 48) {
			for (const next of ["bottom", "top", "right", "left"] as const) {
				if (room[next] > room[side]) {
					side = next;
				}
			}
		}
	}

	const vertical = side === "top" || side === "bottom";
	const near = vertical ? left : top;
	const far = vertical ? right : bottom;
	const span = vertical ? box.width : box.height;
	const center = (vertical ? box.x : box.y) + span / 2;
	const end = center > (near + far) / 2;
	const total = vertical ? view.width : view.height;
	// 幅の広い起点でも先端を中心に向け、矢印の両肩と角丸の間に余白を取る。
	const inset = arrow ? Math.min(24, (far - near) / 2) : 0;
	let aim = Math.max(near + inset, Math.min(far - inset, center));

	if (arrow) {
		// 画面の端の小さな起点では、角丸の余白より起点から外れないことを優先する。
		const start = vertical ? box.x : box.y;
		const onAnchor = Math.max(start, Math.min(start + span, aim));

		aim = Math.max(near + GAP * 2, Math.min(far - GAP * 2, onAnchor));
	}

	const offset = arrow ? Math.max(inset, Math.min(span / 2, 48)) : span / 2;
	const edge = end ? Math.min(far, aim + offset) : Math.max(near, aim - offset);
	const across = end ? edge - near : far - edge;
	const line = side === "top" ? top + room.top : side === "bottom" ? bottom - room.bottom
		: side === "left" ? left + room.left : right - room.right;
	const panel: Record<string, string> = {
		[vertical ? end ? "right" : "left" : end ? "bottom" : "top"]: `${end ? total - edge : edge}px`,
		[vertical ? side === "top" ? "bottom" : "top" : side === "left" ? "right" : "left"]:
			`${side === "top" ? view.height - line : side === "left" ? view.width - line : line}px`,
		"max-width": `${vertical ? across : room[side]}px`,
		"max-height": `${vertical ? room[side] : across}px`,
	};

	if (arrow) {
		panel[vertical ? "min-width" : "min-height"] = `${Math.abs(edge - aim) + inset}px`;
	}

	return { panel, side, aim, line, vertical };
}

/** 通常の説明表示を要素のそばに置く。 */
export function beside(
	box: Box, width: number, height: number, placement?: Placement,
): Record<string, string> {
	return callout(box, {
		width, height, keyboardHeight: 0, safeArea: { left: 0, right: 0, top: 0, bottom: 0 },
	}, placement, false).panel;
}

/** しっぽの三角形。面との継ぎ目が見えないよう、根元の 1px を面に重ねる。 */
const TIPS: Record<Placement, string> = {
	top: "polygon(0px 0px, 16px 0px, 16px 1px, 8px 9px, 0px 1px)",
	bottom: "polygon(8px 0px, 16px 8px, 16px 9px, 0px 9px, 0px 8px)",
	left: "polygon(0px 0px, 1px 0px, 9px 8px, 1px 16px, 0px 16px)",
	right: "polygon(0px 8px, 8px 0px, 9px 0px, 9px 16px, 8px 16px)",
};

/** 面と同じ色の小さな切り抜き。ガラスのために 2 枚目の OS の面を作らない。 */
function pointer(
	position: ReturnType<typeof callout>, variant?: "regular" | "clear", extra?: string,
): VNode {
	const { side, aim, line, vertical } = position;
	const along = side === "top" || side === "left" ? line - 1 : line - GAP;
	// SDK の暦などの面はガラスでも不透明に塗るので、しっぽも同じ塗りにする。
	const solid = variant === undefined || extra?.split(" ").includes("ruvo-picker-panel");
	const frost = !solid && (variant === "clear" ? "ruvo-glass ruvo-glass-clear" : "ruvo-glass");

	return jsx("view", {
		class: ["ruvo-popover-arrow", `ruvo-tip-${side}`, frost, extra].filter(Boolean).join(" "),
		"aria-hidden": true,
		pointerEvents: "none",
		style: {
			left: `${vertical ? aim - GAP : along}px`,
			top: `${vertical ? along : aim - GAP}px`,
			width: `${vertical ? GAP * 2 : GAP + 1}px`,
			height: `${vertical ? GAP + 1 : GAP * 2}px`,
			"clip-path": TIPS[side],
			// 不透明な面の色は、従来どおり矢印の `color` で変えられる。
			...(solid ? { "background-color": "currentColor" } : {
				// ガラスの塗りとぼかしは CSS に任せ、小さな三角に不要な縁と影だけを消す。
				border: "none",
				"border-radius": "0",
				"box-shadow": "none",
			}),
		},
	});
}

/** 要素のそばに、好きな中身の面を出す。 */
export const Popover: Component<PopoverProps> = (props) => {
	const {
		visible, onClose, onDismiss, content, nativeWheels, placement, arrow = true,
		glass = Platform.os === "ios", panelClass, children, ...rest
	} = props;
	const variant = glass === true ? "regular" : glass || undefined;
	const { attach, measure, cancel } = useAnchor(rest.ref);
	const [box, setBox] = useState<Box | null>(null);
	const viewport = useViewport();
	const system = !!nativeWheels && hasDialog("popover");
	const latest = useRef(props);

	latest.current = props;

	useLayoutEffect(() => {
		if (!visible || !system || !nativeWheels) {
			return;
		}

		// 開いた瞬間の範囲と値だけを固定する。測定待ちの更新でも、表示中の再描画でも開き直さない。
		const { width = 280, rowHeight = 40, padding = 12 } = nativeWheels;
		const columns = nativeWheels.columns.map(({ min, max, value, prefix, suffix }) =>
			({ min, max, value, prefix, suffix }));
		let close: (() => void) | undefined;

		measure((x, y, w, h) => {
			close = openDialog({
				kind: "popover", buttons: [], cancelable: true, anchor: [x, y, w, h],
				popover: { placement, arrow, width, rowHeight, padding, columns },
			}, ({ text }) => {
				close = undefined;
				const callbacks = latest.current;
				const values = text.split(",").map(Number);

				if (/^-?\d+(,-?\d+)*$/.test(text) && values.length === columns.length
					&& columns.every(({ min, max }, i) => values[i] >= min && values[i] <= max)
					&& columns.some(({ value }, i) => values[i] !== value)) {
					callbacks.nativeWheels?.onCommit?.(values);
				}
				callbacks.onClose?.();
				callbacks.onDismiss?.();
			});
		});
		return () => {
			cancel();
			if (close) {
				close();
				latest.current.onDismiss?.();
			}
		};
	}, [visible, system, measure, cancel]);

	const drawn = visible && !system;

	useLayoutEffect(() => {
		if (!drawn) {
			setBox(null);
			return;
		}
		measure((x, y, width, height) => setBox({ x, y, width, height }));
		return cancel;
	}, [drawn, viewport, measure, cancel]);

	const [at, exit] = useExitValue(drawn ? box : null, CLOSING);
	const closing = !drawn;
	const body = useExitContent(drawn, at !== null, system ? null : content);
	const position = at && callout(at, viewport, placement, arrow);

	useDismiss(at !== null, onDismiss);

	const frost = variant === "clear" ? "ruvo-glass ruvo-glass-clear" : "ruvo-glass";
	const classes = ["ruvo-panel ruvo-popover", variant && frost, panelClass]
		.filter(Boolean).join(" ");

	const panel = position && jsx("view", {
		class: closing
			? "ruvo-overlay ruvo-menu-overlay ruvo-popover-overlay ruvo-leaving"
			: "ruvo-overlay ruvo-menu-overlay ruvo-popover-overlay",
		// iOS では面と矢印の外側で OS の部品を表示したまま、背景の操作だけを止める。
		"data-popover-overlay": Platform.os === "ios" ? "true" : undefined,
		...modalEvents(closing, () => onClose?.()),
		...exit,
		children: [
			jsx("view", {
				class: classes,
				role: "dialog",
				style: position.panel,
				"data-glass": variant,
				onPress: (event: ClickEvent) => event.stopPropagation(),
				children: withoutTabScroll(body),
			}),
			arrow ? pointer(position, variant, panelClass) : null,
		],
	});

	return jsx("view", { ...rest, ref: attach, children: [children, panel] });
};

/** マウスを重ねるか長押しすると、短い説明を出す。 */
export const Tooltip: Component<TooltipProps> = (props) => {
	const {
		label, delay = 300, placement, children, onPointerEnter, onPointerLeave, onLongPress,
		onPressOut, ...rest
	} = props;
	const { attach, measure, cancel } = useAnchor(rest.ref);
	const timer = useRef<number | undefined>(undefined);
	const [box, setBox] = useState<Box | null>(null);
	const viewport = useViewport();
	/** 前のホバー予約と、離れた後に返ってくる測定結果を破棄する。 */
	const clear = (): void => {
		cancel();
		if (timer.current !== undefined) {
			clock.clearTimeout(timer.current);
			timer.current = undefined;
		}
	};
	const show = (): void => {
		clear();
		measure((x, y, width, height) => setBox({ x, y, width, height }));
	};
	const hide = (): void => {
		clear();
		setBox(null);
	};

	useLayoutEffect(() => clear, []);

	const [at, exit] = useExitValue(box, CLOSING);

	return jsx("view", {
		"aria-description": label,
		...rest,
		ref: attach,
		// 長押しをアプリも使うときは、OS の長押しの時間を変えない。
		delayLongPress: rest.delayLongPress ?? (onLongPress ? undefined : delay),
		onPointerEnter: (event: PointerEvent) => {
			onPointerEnter?.(event);

			if (event.pointerType === "mouse") {
				clear();
				timer.current = clock.setTimeout(show, delay);
			}
		},
		onPointerLeave: (event: PointerEvent) => {
			onPointerLeave?.(event);
			hide();
		},
		onLongPress: (event: ClickEvent) => {
			onLongPress?.(event);
			show();
		},
		onPressOut: (event: PointerEvent) => {
			onPressOut?.(event);
			hide();
		},
		children: [
			children,
			at && jsx("view", {
				class: box ? "ruvo-tooltip" : "ruvo-tooltip ruvo-leaving",
				"aria-hidden": true,
				style: callout(at, viewport, placement, false).panel,
				...exit,
				children: jsx("text", { children: label }),
			}),
		],
	});
};

withParts(Popover, {
	overlay: "ruvo-menu-overlay",
	panel: "ruvo-popover",
	arrow: "ruvo-popover-arrow",
});
withParts(Tooltip, { bubble: "ruvo-tooltip" });
