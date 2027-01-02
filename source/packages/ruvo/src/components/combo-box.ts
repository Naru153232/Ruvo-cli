// 候補を出しながら、好きな文字も入力できる欄。
import { useViewport } from "ruvo/app";
import { jsx, withParts } from "ruvo/jsx-runtime";
import type {
	Child, Component, ElementHandle, ElementProps, KeyEvent, Parts, VNode,
} from "ruvo/jsx-runtime";
import { GlassView, ScrollerContext, withoutTabScroll } from "ruvo/layout";
import { VirtualList } from "ruvo/list";
import type { VirtualListHandle } from "ruvo/list";
import { dropdown } from "ruvo/menu-layout";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { host } from "ruvo/operation";
import { styleText } from "ruvo/props";
import { useContext, useEffect, useMemo, useRef, useState } from "ruvo/state";
import { clock, useExit } from "ruvo/timer";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;
type Box = { x: number; y: number; width: number; height: number };

/** 絞り込んだ一覧での位置と、選択済み・矢印で移動中の区別。 */
export type ComboBoxOptionState = { index: number; selected: boolean; active: boolean };

export type ComboBoxProps = ViewProps & NativeChoice & {
	value: string;
	/** 入力でも、候補を選んでも呼ぶ。 */
	onChange?: (value: string) => void;
	/** 候補。入力した文字を含むものに絞る。 */
	options: readonly string[];
	placeholder?: string;
	disabled?: boolean;
	/** 入力欄と候補をガラスにする。省略すると regular。false で従来の表示。 */
	glass?: boolean | "regular" | "clear";
	/** ガラスに重ねる半透明の色。 */
	tint?: string;
	/** 開閉を表す矢印の中身を置き換える。 */
	renderIndicator?: (open: boolean) => Child;
	/** 候補の文字と選択印を置き換える。選ぶ操作は引き続き行が受け持つ。 */
	renderOption?: (option: string, state: ComboBoxOptionState) => Child;
} & Parts<"field" | "input" | "toggle" | "indicator" | "list" | "option" | "selectedOption"
	| "activeOption" | "label" | "mark">;

/** 欄を離れてから候補を閉じるまでの時間 (ミリ秒)。 */
const LINGER = 200;
/** 標準の行の高さ。長い一覧はこの6行分までとし、各行の実際の高さは測る。 */
const ROW = 44;
const VISIBLE_ROWS = 6;

/** 閉じている間は候補を調べない。入力が候補と一致したら、ほかへ移れるようにすべて出す。 */
function matches(options: readonly string[], value: string, shown: boolean): readonly string[] {
	if (!shown) {
		return [];
	}

	if (!value || options.includes(value)) {
		return options;
	}

	const query = value.toLowerCase();

	return options.filter((option) => option.toLowerCase().includes(query));
}

/** 入れ子の一覧や横スクロールでも、固定表示の候補を欄の移動に合わせる。 */
function useAnchor(): ReturnType<typeof useState<Box | null>> {
	const parent = useContext(ScrollerContext);
	const [box, setBox] = useState<Box | null>(null);
	const shown = box !== null;

	useEffect(() => {
		if (!shown || !parent) {
			return;
		}

		/** 次のレイアウト測定を待たず、親が動いた量だけ移す。 */
		const move = (dx: number, dy: number): void => {
			setBox((old) => old && { ...old, x: old.x + dx, y: old.y + dy });
		};

		for (let node: typeof parent | null = parent; node; node = node.parent) {
			(node.position.listeners ??= new Set()).add(move);
		}

		return () => {
			for (let node: typeof parent | null = parent; node; node = node.parent) {
				const { position } = node;

				position.listeners?.delete(move);
				if (!position.listeners?.size) {
					position.listeners = undefined;
				}
			}
		};
	}, [parent, shown]);

	return [box, setBox];
}

/** 入力と候補の選択ができる欄。 */
export const ComboBox: Component<ComboBoxProps> = (props) => {
	const {
		value, onChange, options, placeholder, disabled, native, class: given, className, style,
		glass, tint, renderOption, renderIndicator, ...rest
	} = props;
	const anchor = useRef<ElementHandle | null>(null);
	const field = useRef<ElementHandle | null>(null);
	const listRef = useRef<VirtualListHandle<string> | null>(null);
	const request = useRef<symbol | null>(null);
	const timer = useRef<number | undefined>(undefined);
	const [box, setBox] = useAnchor();
	const [active, setActive] = useState(-1);
	const focused = useRef(false);
	const pressing = useRef(false);
	const viewport = useViewport();
	const { width, height, keyboardHeight, safeArea } = viewport;
	const space = Math.max(0, height - Math.max(keyboardHeight, safeArea.bottom));
	// 標準部品を明示した場合と従来表示では、対応するホストに選択を任せる。
	const prefer = (native === true && glass === undefined) || (native !== false && glass === false);
	const system = nativeControl(prefer && !renderOption && !renderIndicator && !tint, "combo", {
		text: value, placeholder, items: options, disabled: disabled === true,
	}, (event) => {
		if (event.text !== undefined) {
			onChange?.(event.text);
		}
	});
	const variant = glass === false || system ? undefined : glass === "clear" ? "clear" : "regular";
	const shown = box !== null && !disabled && !system;
	const found = useMemo(() => matches(options, value, shown), [options, value, shown]);
	const open = shown && found.length > 0 && box.y + box.height > safeArea.top && box.y < space
		&& box.x + box.width > safeArea.left && box.x < width - safeArea.right;

	// 終了を通知できるホストだけ、アプリの CSS の退場を待つ。指定がなければ次の描画で消える。
	const motion = host()?.hostInfo?.motionEnd === true && !viewport.reducedMotion;
	const [kept, exit] = useExit(open, motion ? 1 : 0);
	/** 最後に開いていた候補の面。退場が終われば手放す。 */
	const last = useRef<VNode | null>(null);
	/** 退場中の行からは選べないようにする。 */
	const opened = useRef(open);

	opened.current = open;

	/** 閉じるまでの待ち時間を取り消す。 */
	const stay = (): void => {
		if (timer.current !== undefined) {
			clock.clearTimeout(timer.current);
			timer.current = undefined;
		}
	};
	/** 遅れて届く測定結果で開き直さない。 */
	const close = (): void => {
		stay();
		request.current = null;
		pressing.current = false;
		setBox(null);
		setActive(-1);
	};
	/** 位置の問い合わせは開くときと画面の大きさが変わったときだけ行う。 */
	const measure = (): void => {
		const element = (variant ? anchor : field).current;

		if (!element) {
			return;
		}

		const id = Symbol();

		request.current = id;
		// 外枠は親に合わせて画面いっぱいに伸びることがあるので、欄そのものを測る。
		element.measureInWindow((x, y, w, h) => {
			if (request.current === id) {
				request.current = null;
				setBox({ x, y, width: w, height: h });
			}
		});
	};
	/** 入力中は今の位置を保つ。 */
	const show = (): void => {
		stay();

		if (!box && !request.current && !disabled && !system) {
			measure();
		}
	};
	/** 欄を離れ、候補を押してもいなければ、少し後に閉じる。 */
	const linger = (): void => {
		if (!focused.current && !pressing.current) {
			stay();
			timer.current = clock.setTimeout(close, LINGER);
		}
	};
	/** 候補を確定し、変更されたときだけ知らせる。 */
	const choose = (option: string): void => {
		if (!opened.current) {
			return;
		}

		close();

		if (option !== value) {
			onChange?.(option);
		}
	};

	// 部品が消えたら、待ち時間と測定の応答を残さない。
	useEffect(() => () => {
		stay();
		request.current = null;
	}, []);
	useEffect(() => {
		if (disabled || system) {
			close();
		}
	}, [disabled, !!system]);
	useEffect(() => {
		if (shown) {
			measure();
		}
	}, [width, height, keyboardHeight, safeArea.top, safeArea.right, safeArea.bottom, safeArea.left]);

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
			const index = (from + step + found.length) % found.length;

			setActive(index);
			listRef.current?.scrollToIndex({ index, animated: false, viewPosition: 0.5 });
		} else if (event.key === "Enter" && open && found[active] !== undefined) {
			event.preventDefault();
			choose(found[active]!);
		} else if ((event.key === "Escape" || event.key === "GoBack") && (box || request.current)) {
			event.preventDefault();
			event.stopPropagation();
			close();
		}
	};

	const input = jsx("input", {
		ref: field,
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
	const toggle = variant && jsx("button", {
		class: "ruvo-combo-toggle", tabIndex: -1, "aria-hidden": true, disabled,
		onPress: () => {
			if (open) {
				close();
			} else {
				field.current?.focus();
				show();
			}
		},
		children: jsx("view", {
			class: [
				"ruvo-combo-indicator", !renderIndicator && "ruvo-combo-arrow", open && "ruvo-open",
			].filter(Boolean).join(" "),
			children: renderIndicator?.(open),
		}),
	});

	/** 描画を差し替えても、候補には同じ選択操作と読み上げ情報を付ける。 */
	const row = (option: string, index: number): VNode => {
		const state = { index, selected: option === value, active: index === active };

		return jsx("view", {
			class: [
				"ruvo-combo-option", state.selected && "ruvo-combo-selected",
				state.active && "ruvo-checked ruvo-combo-active",
			].filter(Boolean).join(" "),
			role: "button", tabIndex: -1,
			"aria-label": option,
			"aria-selected": active < 0 ? state.selected : state.active,
			onPress: () => choose(option),
			children: renderOption ? renderOption(option, state) : [
				jsx("text", { class: "ruvo-combo-label", children: option }),
				variant && state.selected && jsx("text", {
					class: "ruvo-combo-mark", "aria-hidden": true, children: "✓",
				}),
			],
		}, index);
	};
	// ContextMenu と同じ配置で安全領域とキーボードを避ける。幅は入力欄に合わせて伸ばせる。
	const at = open
		? dropdown(box, viewport, Math.min(found.length, VISIBLE_ROWS), false, "auto", width)
		: undefined;

	// 枠線と余白を除いた内側だけをスクロールする。候補が少なければ高さは中身に合わせる。
	const room = at ? Math.max(0, parseFloat(at["max-height"]!) - 10) : 0;
	const virtual = found.length > VISIBLE_ROWS || found.length * ROW > room;
	/** 候補を選ばずに指を離したら、欄を離れた後の待ち時間を数え直す。 */
	const release = (): void => {
		pressing.current = false;
		linger();
	};
	const list = at && box ? jsx(variant ? GlassView : "view", {
		...(variant && { variant, tint }),
		class: [
			"ruvo-combo-list", !variant && "ruvo-combo-plain", virtual && "ruvo-combo-virtual",
		].filter(Boolean).join(" "),
		role: "list",
		style: { ...at, "min-width": `${Math.min(box.width, parseFloat(at["max-width"]!))}px` },
		onPointerDown: () => {
			pressing.current = true;
			stay();
		},
		onPointerUp: release,
		onPointerCancel: release,
		// スクロール通知は動いた要素にだけ届く。長い一覧では内側の仮想一覧で受け取る。
		onScroll: virtual ? undefined : linger,
		children: virtual ? jsx(VirtualList<string>, {
			ref: listRef, height: Math.min(room, ROW * VISIBLE_ROWS), items: found, renderItem: row,
			onScroll: linger,
		}, value) : found.map(row),
	}) : null;

	if (list) {
		last.current = list;
	} else if (!kept || system) {
		last.current = null;
	}

	const previous = list ? null : last.current;
	// 閉じた後は、操作も読み上げも受けない写しだけを動かす。
	const leaving = previous && jsx(previous.type, {
		...previous.props,
		...exit,
		class: `${previous.props.class} ruvo-leaving`,
		pointerEvents: "none",
		"aria-hidden": true,
	}, previous.key ?? undefined);
	const popup = list ?? leaving;

	return jsx("view", {
		...rest,
		"aria-label": undefined,
		...system?.props,
		class: [
			"ruvo-combo", system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		children: [
			variant ? jsx(GlassView, {
				ref: anchor, class: "ruvo-combo-field", variant, tint, children: [input, toggle],
			}) : input,
			popup && withoutTabScroll(popup),
		],
	});
};

withParts(ComboBox, {
	field: "ruvo-combo-field",
	input: "ruvo-combo-input",
	toggle: "ruvo-combo-toggle",
	indicator: "ruvo-combo-indicator",
	list: "ruvo-combo-list",
	option: "ruvo-combo-option",
	selectedOption: "ruvo-combo-selected",
	activeOption: "ruvo-combo-active",
	label: "ruvo-combo-label",
	mark: "ruvo-combo-mark",
}, true);
