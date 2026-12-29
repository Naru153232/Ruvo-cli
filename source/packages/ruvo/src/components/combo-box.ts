// 候補を出しながら、好きな文字も入力できる欄。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementHandle, ElementProps, KeyEvent, VNode } from "ruvo/jsx-runtime";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { beside } from "ruvo/popover";
import { styleText } from "ruvo/props";
import { useEffect, useRef, useState } from "ruvo/state";
import { clock } from "ruvo/timer";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;

export type ComboBoxProps = ViewProps & NativeChoice & {
	value: string;
	/** 入力でも、候補を選んでも呼ぶ。 */
	onChange?: (value: string) => void;
	/** 候補。入力した文字を含むものに絞る。 */
	options: readonly string[];
	placeholder?: string;
	disabled?: boolean;
} & Parts<"input" | "list" | "option">;

type Box = { x: number; y: number; width: number; height: number };

/** 欄を離れてから候補を閉じるまでの時間 (ミリ秒)。候補を押す間に閉じないようにする。 */
const LINGER = 200;

/** 入力と候補の選択ができる欄。 */
export const ComboBox: Component<ComboBoxProps> = (props) => {
	const {
		value, onChange, options, placeholder, disabled, native, class: given, className, style,
		...rest
	} = props;
	const anchor = useRef<ElementHandle | null>(null);
	const timer = useRef<number | undefined>(undefined);
	/** 候補を出す欄の位置。閉じている間は null。 */
	const [box, setBox] = useState<Box | null>(null);
	const [active, setActive] = useState(-1);
	const focused = useRef(false);
	const { width, height } = useViewport();
	// 候補の1つと同じ文字なら、ほかの候補へ移れるようにすべて出す。
	const query = options.includes(value) ? "" : value.toLowerCase();
	const found = options.filter((option) => option.toLowerCase().includes(query));
	const open = box !== null && !disabled && found.length > 0;

	const stay = (): void => {
		if (timer.current !== undefined) {
			clock.clearTimeout(timer.current);
			timer.current = undefined;
		}
	};
	const close = (): void => {
		stay();
		setBox(null);
		setActive(-1);
	};
	const show = (): void => {
		stay();
		anchor.current?.measureInWindow((x, y, w, h) => setBox({ x, y, width: w, height: h }));
	};
	/** 欄を離れていたら、少し後に閉じる。 */
	const linger = (): void => {
		if (!focused.current) {
			stay();
			timer.current = clock.setTimeout(close, LINGER);
		}
	};
	const choose = (option: string): void => {
		close();

		if (option !== value) {
			onChange?.(option);
		}
	};

	useEffect(() => stay, []);
	// 無効になったら閉じる。もう一度使えるようになっても、勝手に開かない。
	useEffect(() => {
		if (disabled) {
			close();
		}
	}, [disabled]);

	const system = nativeControl(native, "combo", {
		text: value,
		placeholder,
		items: options,
		disabled: disabled === true,
	}, (event) => {
		if (event.text !== undefined) {
			onChange?.(event.text);
		}
	});

	/** 上下で候補を移り、Enter で選び、Escape で閉じる。 */
	const press = (event: KeyEvent): void => {
		if (event.key === "ArrowDown" || event.key === "ArrowUp") {
			event.preventDefault();

			if (!open) {
				show();
				return;
			}

			const step = event.key === "ArrowDown" ? 1 : -1;
			const from = active < 0 && step < 0 ? 0 : active;

			setActive((from + step + found.length) % found.length);
		} else if (event.key === "Enter" && open && found[active] !== undefined) {
			event.preventDefault();
			choose(found[active]!);
		} else if ((event.key === "Escape" || event.key === "GoBack") && open) {
			event.preventDefault();
			event.stopPropagation();
			close();
		}
	};

	const input = jsx("input", {
		class: "ruvo-combo-input",
		role: "combobox",
		"aria-label": props["aria-label"],
		"aria-expanded": open,
		value,
		placeholder,
		disabled,
		onChangeText: (text: string) => {
			onChange?.(text);
			setActive(-1);
			show();
		},
		onFocus: () => {
			focused.current = true;
			show();
		},
		onPress: show,
		onBlur: () => {
			focused.current = false;
			linger();
		},
		onKeyDown: press,
	});

	const at = open && !system
		? beside(box!, width, height, box!.y + box!.height / 2 > height / 2 ? "top" : "bottom")
		: undefined;
	const list = at ? jsx("view", {
		class: "ruvo-combo-list",
		role: "list",
		// 幅が画面いっぱいの欄でも、候補は画面からはみ出さない。
		style: { ...at, "min-width": `${Math.min(box!.width, parseFloat(at["max-width"]!))}px` },
		onPointerDown: stay,
		// 候補を選ばずに指を離したら、欄を離れた後の「閉じる」をやり直す。
		onPointerUp: linger,
		onPointerCancel: linger,
		children: found.map((option, index): VNode => jsx("view", {
			class: index === active ? "ruvo-combo-option ruvo-checked" : "ruvo-combo-option",
			role: "listitem",
			"aria-selected": index === active,
			onPress: () => choose(option),
			children: jsx("text", { children: option }),
		}, option)),
	}) : null;

	return jsx("view", {
		...rest,
		"aria-label": undefined,
		ref: anchor,
		...system?.props,
		class: [
			"ruvo-combo", system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		children: [input, list],
	});
};

withParts(ComboBox, {
	input: "ruvo-combo-input",
	list: "ruvo-combo-list",
	option: "ruvo-combo-option",
}, true);
