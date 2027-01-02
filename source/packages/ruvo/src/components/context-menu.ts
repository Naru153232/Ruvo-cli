// 右クリックか長押しで開くメニュー。開閉の状態は部品が持つ。OS のメニューがあれば、それを開く。
// iOS の長押しは、中身を要素の属性で先に渡し、OS がプレビュー付きのメニューを開く。
// Android の長押しは、プレビューを浮かせて Ruvo が描く。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import { modalEvents } from "ruvo/modal-events";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import { dropdown, useAnchor } from "ruvo/menu-layout";
import type { MenuPlacement } from "ruvo/menu-layout";
import { menuActions, menuItems, useMenuTrigger } from "ruvo/menu-trigger";
import type {
	Child, ClickEvent, Component, ElementHandle, ElementProps, Style, VNode,
} from "ruvo/jsx-runtime";
import { Platform } from "ruvo/environment";
import { hasDialog, openDialog } from "ruvo/native-dialog";
import { styleText } from "ruvo/props";
import type { SystemButtonProps } from "ruvo/system-button";
import { useEffect, useLayoutEffect, useRef, useState } from "ruvo/state";
import { trace } from "ruvo/runtime";
import { useExitValue } from "ruvo/timer";

export type ContextMenuItem = {
	label: string;
	onPress: () => void;
	disabled?: boolean;
	/** 削除など、元に戻せない操作。赤い文字で表示する。 */
	destructive?: boolean;
	/** 選択中の印を付ける。 */
	checked?: boolean;
	/** iOS の標準メニュー用の単色アイコン。import した SVG または SVG の文字列。 */
	icon?: string;
	/** この項目の前でメニューのグループを分ける。 */
	separatorBefore?: boolean;
};

export type { MenuPlacement } from "ruvo/menu-layout";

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
	/** `false` で Ruvo が描く。iOS の `mode="dropdown"` は `true` で OS に位置を任せる。 */
	native?: boolean;
	/**
	 * iOS と Android の長押しで浮かせて見せる中身。省略すると子。
	 * `false` でプレビューを出さず、OS のメニューを開く。`"dropdown"` では使わない。
	 */
	preview?: Child;
	/** 長押しのプレビューを押し、メニューが閉じ終わったときに一度だけ呼ぶ。 */
	onPreviewPress?: () => void;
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
	onPreviewPress?: () => void;
};

/** 画面の端とメニューの間に残す幅。 */
const MARGIN = 8;

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = 150;

/**
 * 開いた点から、画面の広いほうへ伸びる位置を決める。
 * メニューの大きさは配置するまで分からないので、近い端からの距離で指定する。
 */
function place(at: Position, width: number, height: number): Record<string, string> {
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

type MenuOptions = Pick<
	ContextMenuProps, "items" | "title" | "onOpen" | "onClose" | "native" | "placement"
>;

/** `Select` のような部品が、開閉と配置を共通にしたまま行の見た目だけを変える。 */
type MenuLook = {
	panelClass: string;
	row: (item: ContextMenuItem, index: number, press: (event: ClickEvent) => void) => VNode;
};

/** メニューを開く関数と、Ruvo が描くときに表示する要素を返す。 */
export function useMenu(
	options: MenuOptions, target?: { current: ElementHandle | null }, look?: MenuLook,
): {
	open: (x: number, y: number) => void;
	lift: (x: number, y: number, lifted: Lifted) => void;
	drop: (x: number, y: number, width: number, height: number) => void;
	/** Ruvo が描いたメニューを閉じる。開いていなければ何もしない。 */
	close: () => boolean;
	/** OS のメニューも含めて閉じる。 */
	dismiss: () => void;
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
	/** Ruvo が描いて開いているか。描き直す前の重ねた開閉を数えない。 */
	const drawn = useRef(false);
	const pendingPreview = useRef<(() => void) | undefined>(undefined);

	// 画面の回転やキーボードで基準のボタンも動く。閉じた後の古い応答で開き直さない。
	useEffect(() => {
		if (at?.height === undefined || !target?.current) {
			return;
		}

		let active = true;

		target.current.measureInWindow((x, y, width, height) => {
			if (active) {
				setAt((current) => current === at ? { ...at, x, y, width, height } : current);
			}
		});
		return () => {
			active = false;
		};
	}, [viewport]);

	// 閉じた通知だけは、最後に描画できた画面へ送る。
	useLayoutEffect(() => {
		closed.current = onClose;
	}, [onClose]);

	// 部品が消えたら、OS のメニューも残さない。
	useEffect(() => () => shut.current?.(), []);

	const close = (): boolean => {
		if (!drawn.current) {
			return false;
		}

		drawn.current = false;
		setAt(null);
		onClose?.();
		return true;
	};

	const dismiss = (): void => {
		if (!shut.current) {
			close();
			return;
		}

		shut.current();
		shut.current = null;
		setNativeOpen(false);
		closed.current?.();
	};

	/** 行を持たないメニューは開かない。行を自分で描く部品は、空の面もそのまま出す。 */
	const blocked = (): boolean =>
		(items.length === 0 && !look) || shut.current !== null || drawn.current || !!pendingPreview.current;

	/** `point` は OS のメニューを開く点。`anchor` は Ruvo が描くときの位置。 */
	const show = (point: Position, anchor: Position): void => {
		if (blocked()) {
			return;
		}

		if (native === false || (anchor.side && !(native && Platform.os === "ios")) || !hasDialog("menu")) {
			drawn.current = true;
			setAt(anchor);
			onOpen?.();
			return;
		}

		// OS が返す番号は表示時の並び。配列や項目自体が編集されても操作を取り違えない。
		const actions = menuActions(items);

		shut.current = openDialog({
			kind: "menu",
			title,
			at: [point.x, point.y],
			anchor: anchor.width === undefined
				? undefined
				: [anchor.x, anchor.y, anchor.width, anchor.height!],
			cancelable: true,
			buttons: items.map(({ label, disabled, destructive, checked, icon, separatorBefore }) => ({
				label, disabled, checked, icon, separatorBefore, role: destructive ? "destructive" : undefined,
			})),
		}, ({ button, operation }) => {
			shut.current = null;
			setNativeOpen(false);
			closed.current?.();

			if (button !== null) {
				trace(operation, "onPress begin");
				actions[button]?.();
				trace(operation, "onPress end");
			}
		});

		setNativeOpen(true);
		onOpen?.();
	};

	const open = (x: number, y: number): void => show({ x, y }, { x, y });

	/** 要素のプレビューを浮かせて開く。OS のメニューはプレビューを出せないので、Ruvo が描く。 */
	const lift = (x: number, y: number, lifted: Lifted): void => {
		if (blocked()) {
			return;
		}

		drawn.current = true;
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
		/** 閉じた後に重ねて届いた押下では、処理を繰り返さない。 */
		const press = (event: ClickEvent): void => {
			event.stopPropagation();

			if (close()) {
				onPress();
			}
		};

		if (look) {
			return look.row(item, index, press);
		}

		return jsx(
			"button",
			{
				class: item.destructive
					? "ruvo-menu-item ruvo-menu-destructive"
					: "ruvo-menu-item",
				disabled: item.disabled,
				"aria-checked": item.checked,
				onPress: press,
				children: item.checked ? `✓ ${item.label}` : item.label,
			},
			index,
		);
	};

	const [shown, exit] = useExitValue(at, CLOSING);
	const closing = at === null;

	// 複製した子の押下は通さず、退場が終わった後に開いた時の処理を一度だけ実行する。
	useLayoutEffect(() => {
		if (!shown && pendingPreview.current) {
			const press = pendingPreview.current;
			pendingPreview.current = undefined;
			press();
		}
	}, [shown]);

	const lifted = shown?.lifted;
	const placed = lifted && !lifted.custom
		? arrange(lifted.box, items.length, title !== undefined, viewport)
		: null;
	const overlayClass = lifted
		? "ruvo-overlay ruvo-menu-overlay ruvo-menu-lifted"
		: "ruvo-overlay ruvo-menu-overlay";

	/** 浮かせたプレビュー。操作の指定がなければ背景と同じく閉じる。 */
	const lifting = lifted
		? jsx("view", {
			class: "ruvo-menu-preview",
			style: placed?.preview,
			pointerEvents: lifted.onPreviewPress ? "box-only" : "none",
			role: lifted.onPreviewPress ? "button" : undefined,
			onPress: lifted.onPreviewPress ? (event: ClickEvent) => {
				event.stopPropagation();
				if (drawn.current && !closing) {
					pendingPreview.current = lifted.onPreviewPress;
					close();
				}
			} : undefined,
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
			...exit,
			onContextMenu: (event: ClickEvent) => {
				event.preventDefault();
				event.stopPropagation();

				if (!closing) {
					close();
				}
			},
			children: stacked(jsx("view", {
				class: look ? `ruvo-panel ruvo-menu-panel ${look.panelClass}` : "ruvo-panel ruvo-menu-panel",
				style: lifted?.custom ? undefined : placed?.menu ?? (shown.height === undefined
					? place(shown, width, height)
					: dropdown(
						{ x: shown.x, y: shown.y, width: shown.width!, height: shown.height },
						viewport, items.length, title !== undefined, shown.side,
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

	return { open, lift, drop, close, dismiss, isOpen: at !== null || nativeOpen, menu };
}

/** 子の上で右クリックか長押しをすると、`items` のメニューを開く。 */
export const ContextMenu: Component<ContextMenuProps> = (props) => {
	const {
		items, title, onOpen, onClose, native, children, onContextMenu, onPress,
		preview, onPreviewPress, placement, mode = "context", class: given, className, ...rest
	} = props;
	const { anchor, attach, measure } = useAnchor(rest.ref);
	// iOS の標準メニューは基準の子に重なることがある。MenuButton と長押しの既定値は保つ。
	const anchored = mode === "dropdown" && Platform.os === "ios";
	const { open, lift, drop, isOpen, menu } = useMenu({
		items, title, onOpen, onClose, native: native ?? !anchored, placement,
	}, anchor);
	/** 開いた OS のメニューの項目の処理。開いた後に項目が変わっても取り違えない。 */
	const chosen = useRef<{
		actions: ReturnType<typeof menuActions>;
		preview?: () => void;
	} | null>(null);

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
				measure(drop);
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
		ruvoContextMenu: system && items.length > 0 ? menuItems(title, items) : "",
		ruvoMenuPreviewPress: system && !!onPreviewPress,
		onMenuOpen: () => {
			if (!chosen.current) {
				chosen.current = { actions: menuActions(items), preview: onPreviewPress };
				onOpen?.();
			}
		},
		onMenuClose: ({ index, preview: pressed }: { index: number | null; preview?: boolean }) => {
			const pending = chosen.current;
			if (!pending) {
				return;
			}
			chosen.current = null;
			onClose?.();

			if (pressed) {
				pending.preview?.();
			} else if (index !== null) {
				pending.actions[index]?.();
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

			measure((left, top, width, height) => {
				lift(x, y, {
					box: { x: left, y: top, width, height },
					className: className ?? given,
					style: rest.style,
					children: preview ?? children,
					onPreviewPress,
					custom: preview !== undefined && preview !== null,
				});
			});
		},
		children: [children, source, menu],
	});
};

export type MenuButtonProps = Omit<ElementProps["button"], "onPress" | "onClick"> & MenuOptions & {
	/** 文字のボタンに指定すると、対応する iOS でボタンから直接 OS のメニューを開く。 */
	variant?: SystemButtonProps["variant"];
} & Parts<"overlay" | "panel" | "title" | "item">;

/** 押すとメニューを開くボタン。 */
export const MenuButton: Component<MenuButtonProps> = (props) => {
	const {
		items, title, onOpen, onClose, native, placement, children, variant, class: given,
		className, style, ...rest
	} = props;
	const { anchor, attach, measure, cancel } = useAnchor(rest.ref);
	const options = { items, title, onOpen, onClose, native, placement };
	const { drop, isOpen, menu } = useMenu(options, anchor);
	const { control, expanded, events } = useMenuTrigger(props);
	const scope: Record<string, unknown> = { ruvoFocusScope: true };

	// 位置の答えより先に無効になったら、後から開かない。
	useEffect(() => {
		if (rest.disabled) {
			cancel();
		}
	}, [rest.disabled]);

	return jsx("view", {
		class: "ruvo-menu-anchor",
		...scope,
		children: [
			jsx("button", {
				...rest,
				...control?.props,
				...events,
				"aria-expanded": expanded || isOpen,
				class: [
					variant && `ruvo-system-button ruvo-system-${variant}`,
					control && "ruvo-native-size", className ?? given,
				].filter(Boolean).join(" ") || undefined,
				style: control
					? [styleText(control.size), styleText(style)].filter(Boolean).join("; ") : style,
				ref: attach,
				// Ruvo が描く環境とキーボードや読み上げからの押下。
				onPress: () => {
					if (!expanded && !isOpen && !rest.disabled) {
						measure(drop);
					}
				},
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
// iOS の `Toolbar` が、OS の帯に置けるメニューのボタンと見分ける。
Object.assign(MenuButton, { $$bar: "menu" });
