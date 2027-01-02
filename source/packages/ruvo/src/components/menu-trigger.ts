// iOS がボタンから直接開くメニューと、長押しメニューで同じ項目を使う。
import type { ContextMenuItem, MenuButtonProps } from "ruvo/context-menu";
import { Platform } from "ruvo/environment";
import { nativeControl } from "ruvo/native-control";
import type { ControlSpec } from "ruvo/native-control";
import { useRef, useState } from "ruvo/state";

/** 押したときの処理は JS に残し、見た目と順番だけを渡す。 */
export function menuItems(title: string | undefined, items: readonly ContextMenuItem[]): string {
	return JSON.stringify({
		title,
		items: items.map(({ label, disabled, destructive, checked, icon, separatorBefore }) => ({
			label, disabled, destructive, checked, icon, separatorBefore,
		})),
	});
}

/** 開いたときの並びと、メソッドを呼ぶ相手を覚える。 */
export function menuActions(items: readonly ContextMenuItem[]): ((() => void) | undefined)[] {
	return items.map((item) => item.disabled ? undefined : item.onPress.bind(item));
}

type Open = {
	spec: ControlSpec;
	actions: ReturnType<typeof menuActions>;
};

/** OS のボタンで表せる文字のときだけ、配置する時点でメニューを付ける。 */
function buttonSpec(props: MenuButtonProps): ControlSpec | undefined {
	const { children, items, placement, title, variant, native } = props;

	// 素材の参照を含むときは、開く時点で Engine が SVG を解決する経路を使う。
	if (items.some((item) => item.icon) || !variant || native === false || Platform.os !== "ios" || items.length === 0
		|| (placement && placement !== "auto")
		|| (typeof children !== "string" && typeof children !== "number")) {
		return undefined;
	}

	return {
		variant: `menu-${variant}`, items: [String(children)], text: menuItems(title, items),
	};
}

/** メニューが開いている間は、一覧が更新されても項目と処理の組み合わせを変えない。 */
export function useMenuTrigger(props: MenuButtonProps): {
	control: ReturnType<typeof nativeControl>;
	expanded: boolean;
	events?: Record<string, unknown>;
} {
	const pending = useRef<Open | null>(null);
	const [expanded, setExpanded] = useState(false);
	const spec = pending.current?.spec ?? buttonSpec(props);
	const { disabled, items, onOpen, onClose } = props;
	const control = spec && nativeControl(true, "button", {
		...spec, disabled: disabled === true,
	});
	const events = control && spec && {
		/** 画面に表示した項目と処理を一緒に覚える。 */
		onMenuOpen() {
			if (!pending.current && !disabled) {
				pending.current = { spec, actions: menuActions(items) };
				setExpanded(true);
				onOpen?.();
			}
		},
		/** 長押しメニューと同じく、閉じる通知の後に一度だけ選択を伝える。 */
		onMenuClose({ index }: { index: number | null }) {
			const opened = pending.current;

			if (!opened) {
				return;
			}

			pending.current = null;
			setExpanded(false);
			onClose?.();

			if (!disabled && index !== null) {
				opened.actions[index]?.();
			}
		},
	};

	return { control, expanded, events };
}
