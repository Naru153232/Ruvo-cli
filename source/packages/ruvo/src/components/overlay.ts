// 仕様書12章の、画面に重ねて表示する部品。開閉の状態はアプリが持つ。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { ClickEvent, Component, ElementProps, KeyEvent, VNode } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";
import { useEffect, useRef } from "ruvo/state";
import { useLingering } from "ruvo/timer";

type ViewProps = ElementProps["view"];

export type ModalProps = Omit<ViewProps, "onPress" | "onClick"> & {
	visible: boolean;
	/** 背景を押すか、Escape か戻る操作をすると呼ぶ。閉じるのはアプリが行う。 */
	onClose?: () => void;
	/** `onClose` と同じ。React Native の名前。 */
	onRequestClose?: () => void;
	/** 表示したときに呼ぶ。 */
	onShow?: () => void;
	/** 閉じる動きが終わって、表示をやめたときに呼ぶ。 */
	onDismiss?: () => void;
	/** 開閉の動き。省略すると、`Drawer` と `Sheet` は `"slide"`、`Modal` と `Dialog` は `"fade"`。 */
	animationType?: "none" | "fade" | "slide";
	/** 面と背景を塗らず、後ろの画面を見せる。 */
	transparent?: boolean;
	/** 背景の色。`Modal` は面の色。`transparent` より優先する。 */
	backdropColor?: string;
	/** `false` で、背景を押しても閉じる通知をしない。 */
	closeOnBackdrop?: boolean;
} & Parts<"overlay" | "panel">;

export type DrawerProps = ModalProps & { side?: "left" | "right" } & Parts<"overlay" | "panel">;

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = { none: 0, fade: 200, slide: 250 };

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

/** 背景と、その上の面を作る。属性と子は面に渡す。 */
function overlay(kind: string, props: ModalProps): VNode | null {
	const {
		visible,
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

	const lingering = useLingering(visible, CLOSING[animationType]);
	const shown = visible || (animationType !== "none" && lingering);

	useShown(props, shown);

	// 閉じる動きの間は、操作も戻る操作も受け取らない。
	const closing = !visible;

	if (!shown) {
		return null;
	}

	const closable = onClose !== undefined || onRequestClose !== undefined;
	const close = () => {
		onClose?.();
		onRequestClose?.();
	};

	// `Modal` は面が画面を覆うので、背景の色は面に付ける。
	const isFull = kind === "modal";
	const panelColor = (isFull ? backdropColor : undefined)
		?? (transparent ? "transparent" : undefined);
	const backdrop = (isFull ? undefined : backdropColor)
		?? (transparent ? "transparent" : undefined);
	const own = panelColor === undefined ? "" : `background-color: ${panelColor}`;
	const names = [`ruvo-panel ruvo-${kind}-panel`, className ?? given].filter(Boolean).join(" ");
	const panel = jsx("view", {
		// `aria-label` があれば、支援技術にダイアログの名前として伝える。
		role: "dialog",
		...rest,
		class: names,
		style: own ? [own, styleText(style)].filter(Boolean).join("; ") : style,
		// 面の上の操作が、背景を押したことにならないようにする。
		onPress: (event: ClickEvent) => event.stopPropagation(),
	});
	const motion = animationType === "none" ? "" : ` ruvo-animate-${animationType}`;

	return jsx("view", {
		class: `ruvo-overlay ruvo-${kind}-overlay${motion}${closing ? " ruvo-leaving" : ""}`,
		style: backdrop === undefined ? undefined : { "background-color": backdrop },
		// 閉じられる間は、Escape と OS の戻る操作の届け先になる。
		ruvoBack: closable && !closing ? true : undefined,
		// Engine が、フォーカスと読み上げをこの中に閉じ込める。
		"data-ruvo-modal": closing ? undefined : true,
		pointerEvents: closing ? "none" : undefined,
		onPress: (event: ClickEvent) => {
			// この部品を中に持つ押せる要素へ伝えると、閉じた直後にまた開くことがある。
			event.stopPropagation();

			if (closeOnBackdrop) {
				close();
			}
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
}

/** 画面全体を覆う。 */
export const Modal: Component<ModalProps> = (props) => overlay("modal", props);

/** 中央に小さく表示して、確認や入力を求める。 */
export const Dialog: Component<ModalProps> = (props) => overlay("dialog", props);

/** 画面の下から表示する。 */
export const Sheet: Component<ModalProps> = (props) => overlay("sheet", props);

/** 画面の左か右に表示する。省略すると左。 */
export const Drawer: Component<DrawerProps> = (props) => {
	const { side = "left", ...rest } = props;

	return overlay(side === "right" ? "drawer-right" : "drawer", rest);
};

withParts(Modal, { overlay: "ruvo-modal-overlay", panel: "ruvo-modal-panel" });
withParts(Dialog, { overlay: "ruvo-dialog-overlay", panel: "ruvo-dialog-panel" });
withParts(Sheet, { overlay: "ruvo-sheet-overlay", panel: "ruvo-sheet-panel" });
withParts(Drawer, { overlay: "ruvo-drawer-overlay", panel: "ruvo-drawer-panel" });
