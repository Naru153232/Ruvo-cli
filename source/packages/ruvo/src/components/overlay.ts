// 仕様書12章の、画面に重ねて表示する部品。開閉の状態はアプリが持つ。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { BottomSheet } from "ruvo/bottom-sheet";
import { withoutTabScroll } from "ruvo/layout";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { withParts } from "ruvo/jsx-runtime";
import { modalEvents } from "ruvo/modal-events";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { ClickEvent, Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";
import { useEffect, useRef, useState } from "ruvo/state";
import { EXIT_LIMIT, SYSTEM_CLOSING, useExit, useExitContent } from "ruvo/timer";

type ViewProps = ElementProps["view"];

export type ModalProps = Omit<ViewProps, "onPress" | "onClick"> & NativeChoice & {
	visible: boolean;
	/** 背景を押すか、Escape か戻る操作をすると呼ぶ。閉じるのはアプリが行う。 */
	onClose?: () => void;
	/** `onClose` と同じ。React Native の名前。 */
	onRequestClose?: () => void;
	/** 表示したときに呼ぶ。 */
	onShow?: () => void;
	/** 閉じる動きが終わって、表示をやめたときに呼ぶ。 */
	onDismiss?: () => void;
	/** 開閉の動き。省略すると OS に従う。Ruvo が描く場合は、`Drawer` と `Sheet` は `"slide"`、`Modal` と `Dialog` は `"fade"`。 */
	animationType?: "none" | "fade" | "slide";
	/** 面と背景を塗らず、後ろの画面を見せる。 */
	transparent?: boolean;
	/** 背景の色。`Modal` は面の色。`transparent` より優先する。 */
	backdropColor?: string;
	/** `false` で、背景を押しても閉じる通知をしない。 */
	closeOnBackdrop?: boolean;
} & Parts<"overlay" | "panel">;

export type DrawerProps = ModalProps & { side?: "left" | "right" } & Parts<"overlay" | "panel">;

/**
 * 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。終了を通知できる
 * ホストでは動きの終わりを待つので、アプリの CSS で長さを変えられる。
 */
const CLOSING = { none: 0, fade: 150, slide: 200 };

/** 表示の始めと終わりを知らせる。 */
function useShown(props: ModalProps, shown: boolean): void {
	// 閉じるときは、最後に描いたときの関数を呼ぶ。
	const latest = useRef(props);

	latest.current = props;

	useEffect(() => {
		if (!shown) {
			return;
		}

		latest.current.onShow?.();

		return () => latest.current.onDismiss?.();
	}, [shown]);
}

/** 背景や動きに独自の指定があれば、それを再現できる Ruvo の画面を使う。 */
function systemPresentation(kind: string, props: ModalProps): boolean {
	return props.native !== false && !props.transparent && props.backdropColor === undefined
		&& (props.animationType === undefined || props.animationType === (kind === "dialog" ? "fade" : "slide"));
}

/** 背景と、その上の面を作る。属性と子は面に渡す。 */
function overlay(kind: string, props: ModalProps): VNode | null {
	const {
		visible,
		native,
		onClose,
		onRequestClose,
		onShow,
		onDismiss,
		animationType = kind === "modal" || kind === "dialog" ? "fade" : "slide",
		transparent,
		backdropColor,
		closeOnBackdrop = true,
		class: given,
		className,
		style,
		...rest
	} = props;

	const closing = !visible;
	const closable = onClose !== undefined || onRequestClose !== undefined;
	/** Escape や背景の操作を、表示中の面だけに渡す。 */
	const close = (): void => {
		if (!closing) {
			onClose?.();
			onRequestClose?.();
		}
	};
	// OS が閉じる要求を送ってもアプリが表示を続ける場合、同じ面をもう一度開く。
	const [round, setRound] = useState(0);
	const marker = kind !== "sheet" && systemPresentation(kind, props)
		? nativeControl(native, "sheet", {
			variant: kind, text: closing ? "closing" : String(round),
			min: closable && closeOnBackdrop ? "" : "fixed",
		}, (event) => {
			if (event.value === 1 && !closing && closable && closeOnBackdrop) {
				setRound((count) => count + 1);
				close();
			}
		})
		: undefined;
	// OS が閉じる面には CSS の動きがないので、決まった時間だけ待つ。
	const [shown, exit] = useExit(
		visible, marker ? SYSTEM_CLOSING : CLOSING[animationType], marker ? 0 : EXIT_LIMIT,
	);
	const children = useExitContent(visible, shown, props.children);

	useShown(props, shown);

	if (!shown) {
		return null;
	}

	// `Modal` は面が画面を覆うので、背景の色は面に付ける。
	const isFull = kind === "modal";
	const panelColor = (isFull ? backdropColor : undefined)
		?? (transparent ? "transparent" : undefined);
	const backdrop = (isFull ? undefined : backdropColor)
		?? (transparent ? "transparent" : undefined);
	const own = panelColor === undefined ? "" : `background-color: ${panelColor}`;
	const right = kind === "drawer-right";
	const names = [right && "ruvo-drawer-panel", `ruvo-panel ruvo-${kind}-panel`, className ?? given].filter(Boolean).join(" ");
	const panel = jsx("view", {
		// `aria-label` があれば、支援技術にダイアログの名前として伝える。
		role: "dialog",
		...rest,
		...marker?.props,
		children: withoutTabScroll(children),
		class: names,
		style: own ? [own, styleText(style)].filter(Boolean).join("; ") : style,
		// 面の上の操作が、背景を押したことにならないようにする。
		onPress: (event: ClickEvent) => event.stopPropagation(),
	});
	const motion = marker || animationType === "none" ? "" : ` ruvo-animate-${animationType}`;

	return jsx("view", {
		class: `ruvo-overlay${right ? " ruvo-drawer-overlay" : ""} ruvo-${kind}-overlay${motion}${closing ? " ruvo-leaving" : ""}`,
		style: marker ? { "background-color": "transparent" }
			: backdrop === undefined ? undefined : { "background-color": backdrop },
		...modalEvents(closing, close, { back: closable, closeOnBackdrop }),
		...exit,
		children: panel,
	});
}

/** 画面全体を覆う。 */
export const Modal: Component<ModalProps> = (props) => overlay("modal", props);

/** 中央に小さく表示して、確認や入力を求める。 */
export const Dialog: Component<ModalProps> = (props) => overlay("dialog", props);

/** Ruvo が描く面。表示方法を切り替えてもフックの順序を保つ。 */
const CustomSheet: Component<ModalProps> = (props) => overlay("sheet", props);

/** 画面の下から表示する。OS のシートには中身の高さで止まる面を載せる。 */
export const Sheet: Component<ModalProps> = (props) => {
	if (!systemPresentation("sheet", props) || !nativeControl(props.native, "sheet", {})) {
		return jsx(CustomSheet, props);
	}

	const {
		closeOnBackdrop = true, onClose, onRequestClose, animationType, transparent, backdropColor,
		...rest
	} = props;

	return jsx(BottomSheet, {
		...rest, handle: false, dismissible: closeOnBackdrop && Boolean(onClose || onRequestClose),
		/** どちらの名前でも閉じる操作を受け取る。 */
		onClose() {
			onClose?.();
			onRequestClose?.();
		},
	});
};

/** 画面の左か右に表示する。省略すると左。 */
export const Drawer: Component<DrawerProps> = (props) => {
	const { side = "left", ...rest } = props;

	return overlay(side === "right" ? "drawer-right" : "drawer", rest);
};

withParts(Modal, { overlay: "ruvo-modal-overlay", panel: "ruvo-modal-panel" }, true);
withParts(Dialog, { overlay: "ruvo-dialog-overlay", panel: "ruvo-dialog-panel" }, true);
withParts(Sheet, { overlay: "ruvo-sheet-overlay", panel: "ruvo-sheet-panel" }, true);
withParts(Drawer, { overlay: "ruvo-drawer-overlay", panel: "ruvo-drawer-panel" }, true);
