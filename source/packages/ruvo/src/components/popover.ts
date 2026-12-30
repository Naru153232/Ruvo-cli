// 要素のそばに小さな面を出す部品。吹き出しと、短い説明。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, ClickEvent, Component, ElementHandle, ElementProps, KeyEvent, PointerEvent, VNode,
} from "ruvo/jsx-runtime";
import { useEffect, useRef, useState } from "ruvo/state";
import { clock, useLingeringValue } from "ruvo/timer";

type ViewProps = ElementProps["view"];
type Box = { x: number; y: number; width: number; height: number };

export type PopoverProps = ViewProps & {
	visible: boolean;
	/** 外側を押すか、Escape か戻る操作をすると呼ぶ。閉じるのはアプリが行う。 */
	onClose?: () => void;
	/** 閉じる動きが終わって、面が消えたときに呼ぶ。 */
	onDismiss?: () => void;
	/** 出す面の中身。`children` は、面が指す要素。 */
	content: Child;
	/** 出す側。省略すると、広いほうの上か下。 */
	placement?: Placement;
	/** 指す要素へ向く矢印を出す。省略すると `true`。`glass` の面には出さない。 */
	arrow?: boolean;
	/** 面を OS のガラスにする。`GlassView` と同じで、ないOSでは Ruvo がぼかす。 */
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

/** 要素と面、面と画面の端の間に残す幅。 */
const GAP = 8;

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = 150;

/** 指す要素の上下か左右で、画面からはみ出さない側に寄せた位置を返す。 */
export function beside(
	box: Box, width: number, height: number, placement?: Placement,
): Record<string, string> {
	if (placement === "left" || placement === "right") {
		// 面の高さは配置するまで分からないので、近いほうの端に要素とそろえる。
		const isLower = box.y + box.height / 2 > height / 2;
		const top = Math.max(isLower ? height - box.y - box.height : box.y, GAP);
		const side = placement === "right" ? box.x + box.width : width - box.x;
		const across = Math.max(side, 0) + GAP;

		return {
			[placement === "right" ? "left" : "right"]: `${across}px`,
			[isLower ? "bottom" : "top"]: `${top}px`,
			"max-width": `${Math.max(width - across - GAP, 0)}px`,
			"max-height": `${Math.max(height - top - GAP, 0)}px`,
		};
	}

	const above = placement
		? placement === "top"
		: box.y + box.height / 2 > height / 2;
	const isRight = box.x + box.width / 2 > width / 2;
	const across = Math.max(isRight ? width - box.x - box.width : box.x, GAP);
	const down = Math.max(above ? height - box.y : box.y + box.height, 0) + GAP;

	return {
		[isRight ? "right" : "left"]: `${across}px`,
		[above ? "bottom" : "top"]: `${down}px`,
		"max-width": `${Math.max(width - across - GAP, 0)}px`,
		"max-height": `${Math.max(height - down - GAP, 0)}px`,
	};
}

/** 面の辺と指す要素の間に置く三角。先は要素の中央を向く。 */
function pointer(
	box: Box, width: number, height: number, placement?: Placement, extra?: string,
): VNode {
	const side = placement
		?? (box.y + box.height / 2 > height / 2 ? "top" : "bottom");
	const isSide = side === "left" || side === "right";
	const [w, h] = isSide ? [GAP, GAP * 2] : [GAP * 2, GAP];
	// 面の角の丸みにかからない位置にする。
	const inside = (value: number, size: number): number =>
		Math.min(Math.max(value, GAP + 12), Math.max(size - GAP - 12, GAP + 12)) - GAP;
	const x = inside(box.x + box.width / 2, width);
	const y = inside(box.y + box.height / 2, height);
	const place = {
		top: { left: x, top: box.y - GAP, d: "M0 0H16L8 8Z" },
		bottom: { left: x, top: box.y + box.height, d: "M0 8H16L8 0Z" },
		left: { left: box.x - GAP, top: y, d: "M0 0V16L8 8Z" },
		right: { left: box.x + box.width, top: y, d: "M8 0V16L0 8Z" },
	}[side];

	return jsx("canvas", {
		class: extra ? `ruvo-popover-arrow ${extra}` : "ruvo-popover-arrow",
		"aria-hidden": true,
		style: {
			left: `${place.left}px`, top: `${place.top}px`, width: `${w}px`, height: `${h}px`,
		},
		commands: JSON.stringify([{ type: "path", d: place.d, fill: "currentColor" }]),
	});
}

/** 要素のそばに、好きな中身の面を出す。 */
export const Popover: Component<PopoverProps> = (props) => {
	const {
		visible, onClose, onDismiss, content, placement, arrow = true, glass, panelClass, children,
		...rest
	} = props;
	const variant = glass === true ? "regular" : glass || undefined;
	const anchor = useRef<ElementHandle | null>(null);
	const [box, setBox] = useState<Box | null>(null);
	const { width, height } = useViewport();

	// 開いたときと画面の大きさが変わったときに、指す要素の位置を調べる。
	useEffect(() => {
		if (visible) {
			anchor.current?.measureInWindow((x, y, w, h) => {
				setBox({ x, y, width: w, height: h });
			});
		} else {
			setBox(null);
		}
	}, [visible, width, height]);

	const at = useLingeringValue(visible ? box : null, CLOSING);
	const closing = !visible;
	const isShown = at !== null;
	const dismissed = useRef(onDismiss);

	dismissed.current = onDismiss;

	useEffect(() => {
		if (isShown) {
			return () => dismissed.current?.();
		}

		return;
	}, [isShown]);

	const frost = variant === "clear" ? "ruvo-glass ruvo-glass-clear" : "ruvo-glass";
	const classes = ["ruvo-panel ruvo-popover", variant && frost, panelClass]
		.filter(Boolean).join(" ");

	const panel = at
		? jsx("view", {
			class: closing
				? "ruvo-overlay ruvo-menu-overlay ruvo-leaving"
				: "ruvo-overlay ruvo-menu-overlay",
			ruvoBack: closing ? undefined : true,
			"data-ruvo-modal": closing ? undefined : true,
			pointerEvents: closing ? "none" : undefined,
			onPress: (event: ClickEvent) => {
				event.stopPropagation();
				onClose?.();
			},
			onKeyDown: (event: KeyEvent) => {
				if (event.key === "Escape" || event.key === "GoBack") {
					event.preventDefault();
					event.stopPropagation();
					onClose?.();
				}
			},
			children: [
				jsx("view", {
					class: classes,
					role: "dialog",
					style: beside(at, width, height, placement),
					"data-glass": variant,
					onPress: (event: ClickEvent) => event.stopPropagation(),
					children: content,
				}),
				arrow && variant === undefined
					? pointer(at, width, height, placement, panelClass)
					: null,
			],
		})
		: null;

	return jsx("view", { ...rest, ref: anchor, children: [children, panel] });
};

/** マウスを重ねるか長押しすると、短い説明を出す。 */
export const Tooltip: Component<TooltipProps> = (props) => {
	const {
		label, delay = 300, placement, children, onPointerEnter, onPointerLeave, onLongPress,
		onPressOut, ...rest
	} = props;
	const anchor = useRef<ElementHandle | null>(null);
	const timer = useRef<number | undefined>(undefined);
	const [box, setBox] = useState<Box | null>(null);
	const { width, height } = useViewport();
	/** 位置を調べた後も、説明を出すか。 */
	const wanted = useRef(false);
	const show = (): void => {
		wanted.current = true;
		anchor.current?.measureInWindow((x, y, w, h) => {
			// 位置の答えより先に指を離したら、後から出さない。
			if (wanted.current) {
				setBox({ x, y, width: w, height: h });
			}
		});
	};
	const hide = (): void => {
		wanted.current = false;

		if (timer.current !== undefined) {
			clock.clearTimeout(timer.current);
			timer.current = undefined;
		}

		setBox(null);
	};

	useEffect(() => hide, []);

	const at = useLingeringValue(box, CLOSING);

	return jsx("view", {
		"aria-description": label,
		...rest,
		ref: anchor,
		// 長押しをアプリも使うときは、OS の長押しの時間を変えない。
		delayLongPress: rest.delayLongPress ?? (onLongPress ? undefined : delay),
		onPointerEnter: (event: PointerEvent) => {
			onPointerEnter?.(event);

			if (event.pointerType === "mouse") {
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
				style: beside(at, width, height, placement),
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
