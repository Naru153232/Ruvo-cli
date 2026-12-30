// 右クリックか長押しで開くメニュー。開閉の状態は部品が持つ。OS のメニューがあれば、それを開く。
// iOS の長押しは、中身を要素の属性で先に渡し、OS がプレビュー付きのメニューを開く。
// Android の長押しは、プレビューを浮かせて Ruvo が描く。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import { modalEvents } from "ruvo/modal-events";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import { beside } from "ruvo/popover";
import type {
	Child, ClickEvent, Component, ElementHandle, ElementProps, Style, VNode,
} from "ruvo/jsx-runtime";
import { Platform } from "ruvo/environment";
import { hasDialog, openDialog } from "ruvo/native-dialog";
import { useEffect, useLayoutEffect, useRef, useState } from "ruvo/state";
import { useLingeringValue } from "ruvo/timer";

export type ContextMenuItem = {
	label: string;
	onPress: () => void;
	disabled?: boolean;
	/** 削除など、元に戻せない操作。赤い文字で表示する。 */
	destructive?: boolean;
	/** 選択中の印を付ける。 */
	checked?: boolean;
};

/**
 * ドロップダウンを出す側。`"auto"` は OS のメニューに任せ、OS のメニューがなければ下か上の
 * 入るほうに出す。ほかの値は、OS のメニューは側を指定できないので Ruvo が描く。
 */
export type MenuPlacement = "auto" | "top" | "bottom" | "left" | "right";

export type ContextMenuProps = ElementProps["view"] & {
	items: readonly ContextMenuItem[];
	/**
	 * `"dropdown"` は、右クリックや長押しではなく、押すと子の下にメニューを開く。
	 * 下に入りきらない位置では上に出る。省略すると `"context"`。
	 */
	mode?: "context" | "dropdown";
	/** `"dropdown"` のメニューを出す位置。省略すると `"auto"`。 */
	placement?: MenuPlacement;
	/** メニューの上に出す見出し。 */
	title?: string;
	/** メニューを開いたときと閉じたときに呼ぶ。 */
	onOpen?: () => void;
	onClose?: () => void;
	/** `false` で、OS のメニューがあっても Ruvo が描く。 */
	native?: boolean;
	/**
	 * iOS と Android の長押しで浮かせて見せる中身。省略すると子。
	 * `false` でプレビューを出さず、OS のメニューを開く。`"dropdown"` では使わない。
	 */
	preview?: Child;
} & Parts<"overlay" | "panel" | "title" | "item" | "preview">;

/** `width` と `height` は、下に開くときの基準の要素の大きさ。 */
type Position = {
	x: number;
	y: number;
	width?: number;
	height?: number;
	lifted?: Lifted;
	side?: Exclude<MenuPlacement, "auto">;
};

/** 浮かせるプレビュー。`box` は元の要素の位置と大きさ。 */
type Lifted = {
	box: { x: number; y: number; width: number; height: number };
	className?: string;
	style?: Style;
	children: Child;
	/** `preview` で指定した中身。元の要素の大きさにせず、中身の大きさで出す。 */
	custom: boolean;
};

/** 画面の端とメニューの間に残す幅。 */
const MARGIN = 8;

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = 150;

/**
 * 開いた点から、画面の広いほうへ伸びる位置を決める。
 * メニューの大きさは配置するまで分からないので、近い端からの距離で指定する。
 */
export function place(at: Position, width: number, height: number): Record<string, string> {
	const isRight = at.x > width / 2;
	const isLower = at.y > height / 2;
	const across = Math.max(isRight ? width - at.x : at.x, MARGIN);
	const down = Math.max(isLower ? height - at.y : at.y, MARGIN);

	return {
		[isRight ? "right" : "left"]: `${across}px`,
		[isLower ? "bottom" : "top"]: `${down}px`,
		"max-height": `${Math.max(height - down - MARGIN, 0)}px`,
	};
}

/** プレビューを出す位置と、その下に出すメニューの位置。 */
function arrange(
	box: Lifted["box"], rows: number, hasTitle: boolean,
	view: { width: number; height: number; safeArea: { top: number; bottom: number } },
): { scale: number; preview: Record<string, string>; menu: Record<string, string> } {
	const top = view.safeArea.top + MARGIN;
	const bottom = view.height - view.safeArea.bottom - MARGIN;
	const room = bottom - top;
	// メニューの高さは配置するまで分からないので、行の数から見積もる。
	const menu = rows * 44 + (hasTitle ? 32 : 0) + 32;
	const limit = Math.max(room - menu - MARGIN, room * 0.4);
	const scale = box.height > limit ? limit / box.height : 1;
	const height = box.height * scale;
	// メニューが下に入らないときは、プレビューを上へずらす。
	const y = Math.max(Math.min(box.y, bottom - menu - MARGIN - height), top);
	const isRight = box.x + box.width / 2 > view.width / 2;
	const across = Math.max(isRight ? view.width - box.x - box.width : box.x, MARGIN);
	const side = isRight ? "right" : "left";
	const under = y + height + MARGIN;

	return {
		scale,
		preview: {
			[side]: `${across}px`,
			top: `${y}px`,
			width: `${box.width * scale}px`,
			height: `${height}px`,
		},
		menu: {
			[side]: `${across}px`,
			top: `${under}px`,
			"max-height": `${Math.max(bottom - under, 0)}px`,
		},
	};
}

/** 元の要素と同じ大きさで描くためのスタイルを足す。 */
function sized(style: Style | undefined, box: Lifted["box"], scale: number): Style {
	const fixed = {
		width: `${box.width}px`,
		height: `${box.height}px`,
		margin: "0",
		transform: `scale(${scale})`,
		"transform-origin": "0 0",
	};

	if (typeof style === "string") {
		const added = Object.entries(fixed).map(([name, value]) => `${name}:${value}`).join(";");

		return `${style};${added}`;
	}

	return { ...style, ...fixed };
}

/** 下に入る余裕があれば下、なければ広いほう。 */
function dropSide(at: Position, height: number): "top" | "bottom" {
	const below = height - at.y - at.height!;

	return below >= Math.min(at.y, 240) ? "bottom" : "top";
}

type MenuOptions = Pick<
	ContextMenuProps, "items" | "title" | "onOpen" | "onClose" | "native" | "placement"
>;

/** メニューを開く関数と、Ruvo が描くときに表示する要素を返す。 */
export function useMenu(options: MenuOptions): {
	open: (x: number, y: number) => void;
	lift: (x: number, y: number, lifted: Lifted) => void;
	drop: (x: number, y: number, width: number, height: number) => void;
	isOpen: boolean;
	menu: VNode | null;
} {
	const { items, title, onOpen, onClose, native, placement = "auto" } = options;
	const [at, setAt] = useState<Position | null>(null);
	/** 開いている OS のメニューを閉じる関数。 */
	const shut = useRef<(() => void) | null>(null);
	const [nativeOpen, setNativeOpen] = useState(false);
	const viewport = useViewport();
	const { width, height } = viewport;
	const closed = useRef(onClose);

	// 閉じた通知だけは、最後に描画できた画面へ送る。
	useLayoutEffect(() => {
		closed.current = onClose;
	}, [onClose]);

	// 部品が消えたら、OS のメニューも残さない。
	useEffect(() => () => shut.current?.(), []);

	const close = () => {
		setAt(null);
		onClose?.();
	};

	/** `point` は OS のメニューを開く点。`anchor` は Ruvo が描くときの位置。 */
	const show = (point: Position, anchor: Position): void => {
		if (items.length === 0 || shut.current) {
			return;
		}

		if (native === false || anchor.side || !hasDialog("menu")) {
			setAt(anchor);
			onOpen?.();
			return;
		}

		// OS が返す番号は表示時の並び。配列や項目自体が編集されても操作を取り違えない。
		const actions = items.map((item) => item.disabled ? undefined : item.onPress.bind(item));

		shut.current = openDialog({
			kind: "menu",
			title,
			at: [point.x, point.y],
			anchor: anchor.width === undefined
				? undefined
				: [anchor.x, anchor.y, anchor.width, anchor.height!],
			cancelable: true,
			buttons: items.map(({ label, disabled, destructive, checked }) => ({
				label, disabled, checked, role: destructive ? "destructive" : undefined,
			})),
		}, ({ button }) => {
			shut.current = null;
			setNativeOpen(false);
			closed.current?.();

			if (button !== null) {
				actions[button]?.();
			}
		});

		setNativeOpen(true);
		onOpen?.();
	};

	const open = (x: number, y: number): void => show({ x, y }, { x, y });

	/** 要素のプレビューを浮かせて開く。OS のメニューはプレビューを出せないので、Ruvo が描く。 */
	const lift = (x: number, y: number, lifted: Lifted): void => {
		if (items.length === 0 || shut.current) {
			return;
		}

		setAt({ x, y, lifted });
		onOpen?.();
	};

	/** 要素を基準に開く。`at` は、要素の枠を受け取れない OS のメニューが開く点。 */
	const drop = (x: number, y: number, w: number, h: number): void =>
		show({ x, y: y + h + 4 }, {
			x, y, width: w, height: h, side: placement === "auto" ? undefined : placement,
		});

	/** 表示した行の処理と、メソッドを呼ぶ相手を一緒に覚える。 */
	const row = (item: ContextMenuItem, index: number): VNode => {
		const onPress = item.onPress.bind(item);

		return jsx(
			"button",
			{
				class: item.destructive
					? "ruvo-menu-item ruvo-menu-destructive"
					: "ruvo-menu-item",
				disabled: item.disabled,
				"aria-checked": item.checked,
				onPress: (event: ClickEvent) => {
					event.stopPropagation();
					close();
					onPress();
				},
				children: item.checked ? `✓ ${item.label}` : item.label,
			},
			index,
		);
	};

	const shown = useLingeringValue(at, CLOSING);
	const closing = at === null;

	const lifted = shown?.lifted;
	const placed = lifted && !lifted.custom
		? arrange(lifted.box, items.length, title !== undefined, viewport)
		: null;
	const overlayClass = lifted
		? "ruvo-overlay ruvo-menu-overlay ruvo-menu-lifted"
		: "ruvo-overlay ruvo-menu-overlay";

	/** 浮かせたプレビュー。押すと背景と同じく閉じる。 */
	const lifting = lifted
		? jsx("view", {
			class: "ruvo-menu-preview",
			style: placed?.preview,
			pointerEvents: "none",
			children: lifted.custom
				? lifted.children
				: jsx("view", {
					class: lifted.className,
					style: sized(lifted.style, lifted.box, placed!.scale),
					children: lifted.children,
				}),
		})
		: null;

	/** `preview` の大きさは配置するまで分からないので、メニューと縦に並べて中央に置く。 */
	const stacked = (panel: VNode): Child => {
		if (!lifted?.custom) {
			return [lifting, panel];
		}

		const isRight = lifted.box.x + lifted.box.width / 2 > width / 2;

		return jsx("view", {
			class: "ruvo-menu-stack",
			style: {
				top: `${viewport.safeArea.top + MARGIN}px`,
				bottom: `${viewport.safeArea.bottom + MARGIN}px`,
				"align-items": isRight ? "flex-end" : "flex-start",
			},
			children: [lifting, panel],
		});
	};

	const menu = shown
		&& jsx("view", {
			class: closing ? `${overlayClass} ruvo-leaving` : overlayClass,
			...modalEvents(closing, close),
			onContextMenu: (event: ClickEvent) => {
				event.preventDefault();
				event.stopPropagation();

				if (!closing) {
					close();
				}
			},
			children: stacked(jsx("view", {
				class: "ruvo-panel ruvo-menu-panel",
				style: lifted?.custom ? undefined : placed?.menu ?? (shown.height === undefined
					? place(shown, width, height)
					: beside(
						{ x: shown.x, y: shown.y, width: shown.width!, height: shown.height },
						width, height, shown.side ?? dropSide(shown, height),
					)),
				onPress: (event: ClickEvent) => event.stopPropagation(),
				children: [
					title === undefined
						? null
						: jsx("text", { class: "ruvo-menu-title", children: title }),
					items.map(row),
				],
			})),
		});

	return { open, lift, drop, isOpen: at !== null || nativeOpen, menu };
}

/** 子の上で右クリックか長押しをすると、`items` のメニューを開く。 */
export const ContextMenu: Component<ContextMenuProps> = (props) => {
	const {
		items, title, onOpen, onClose, native, children, onContextMenu, onPress,
		preview, placement, mode = "context", class: given, className, ...rest
	} = props;
	const { open, lift, drop, isOpen, menu } = useMenu({
		items, title, onOpen, onClose, native, placement,
	});
	const anchor = useRef<ElementHandle | null>(null);
	/** アプリの `ref` にも、同じ要素を渡す。 */
	const outer = useRef(rest.ref);

	outer.current = rest.ref;

	const attach = useRef((element: ElementHandle | null): void => {
		anchor.current = element;

		const given = outer.current;

		if (typeof given === "function") {
			given(element);
		} else if (given) {
			given.current = element;
		}
	}).current;

	/** 開いた OS のメニューの項目の処理。開いた後に項目が変わっても取り違えない。 */
	const chosen = useRef<((() => void) | undefined)[]>([]);

	if (mode === "dropdown") {
		const scope: Record<string, unknown> = { ruvoFocusScope: true };

		return jsx("view", {
			...rest,
			...scope,
			class: ["ruvo-menu-anchor", className ?? given].filter(Boolean).join(" "),
			ref: attach,
			"aria-expanded": isOpen,
			onPress: (event: ClickEvent) => {
				onPress?.(event);
				event.stopPropagation();
				anchor.current?.measureInWindow(drop);
			},
			children: [children, menu],
		});
	}

	// iOS は OS が長押しを受けて、プレビュー付きのメニューを開く。
	const system = Platform.os === "ios" && native !== false && preview !== false
		&& hasDialog("menu");
	// OS はメニューを開くときに中身を待たないので、`preview` は見えない所に先に置いておく。
	const source = system && items.length > 0 && preview !== undefined && preview !== null
		? jsx("view", {
			class: "ruvo-menu-source",
			"aria-hidden": true,
			pointerEvents: "none",
			children: jsx("view", { ruvoMenuPreview: true, children: preview }),
		})
		: null;
	const offered: Record<string, unknown> = {
		// 空の文字列は、外側の OS のメニューをこの中で開かせない印。
		ruvoContextMenu: system && items.length > 0
			? JSON.stringify({
				title,
				items: items.map(({ label, disabled, destructive, checked }) => ({
					label, disabled, destructive, checked,
				})),
			})
			: "",
		onMenuOpen: () => {
			chosen.current = items.map(
				(item) => item.disabled ? undefined : item.onPress.bind(item),
			);
			onOpen?.();
		},
		onMenuClose: ({ index }: { index: number | null }) => {
			onClose?.();

			if (index !== null) {
				chosen.current[index]?.();
			}
		},
	};

	return jsx("view", {
		...rest,
		...(Platform.os === "ios" ? offered : {}),
		class: className ?? given,
		ref: attach,
		onPress,
		onContextMenu: (event: ClickEvent) => {
			onContextMenu?.(event);

			if (items.length === 0) {
				return;
			}

			event.preventDefault();
			event.stopPropagation();

			// OS が同じ長押しでメニューを開く。
			if (system) {
				return;
			}

			const { x, y } = event;

			if (preview === false || !Platform.isMobile || !anchor.current) {
				open(x, y);
				return;
			}

			anchor.current.measureInWindow((left, top, width, height) => {
				lift(x, y, {
					box: { x: left, y: top, width, height },
					className: className ?? given,
					style: rest.style,
					children: preview ?? children,
					custom: preview !== undefined && preview !== null,
				});
			});
		},
		children: [children, source, menu],
	});
};

export type MenuButtonProps = Omit<ElementProps["button"], "onPress" | "onClick"> & MenuOptions & Parts<"overlay" | "panel" | "title" | "item">;

/** 押すとメニューを開くボタン。 */
export const MenuButton: Component<MenuButtonProps> = (props) => {
	const { items, title, onOpen, onClose, native, placement, children, ...rest } = props;
	const button = useRef<ElementHandle | null>(null);
	const { drop, isOpen, menu } = useMenu({ items, title, onOpen, onClose, native, placement });
	const scope: Record<string, unknown> = { ruvoFocusScope: true };

	return jsx("view", {
		class: "ruvo-menu-anchor",
		...scope,
		children: [
			jsx("button", {
				"aria-expanded": isOpen,
				...rest,
				ref: button,
				// ボタンを基準に開く。
				onPress: () => button.current?.measureInWindow(drop),
				children,
			}),
			menu,
		],
	});
};

withParts(ContextMenu, {
	overlay: "ruvo-menu-overlay",
	panel: "ruvo-menu-panel",
	title: "ruvo-menu-title",
	item: "ruvo-menu-item",
	preview: "ruvo-menu-preview",
}, true);
withParts(MenuButton, {
	overlay: "ruvo-menu-overlay",
	panel: "ruvo-menu-panel",
	title: "ruvo-menu-title",
	item: "ruvo-menu-item",
}, true);
