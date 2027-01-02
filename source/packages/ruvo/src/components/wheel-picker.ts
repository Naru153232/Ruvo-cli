// 縦に回して1つを選ぶ部品。OS の部品がなければ、中央に吸い付く一覧を Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Component, ElementHandle, ElementProps, KeyEvent, LayoutEvent, ScrollEvent, VNode,
} from "ruvo/jsx-runtime";
import { ScrollView, withoutTabScroll } from "ruvo/layout";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { styleText } from "ruvo/props";
import { useEffect, useRef, useState } from "ruvo/state";
import { clock } from "ruvo/timer";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;

/** 候補。文字だけなら、それが値にもなる。 */
export type WheelOption = string | { value: string; label: string };

export type WheelPickerProps = ViewProps & NativeChoice & {
	options: readonly WheelOption[];
	value?: string;
	onChange?: (value: string) => void;
} & Parts<"band" | "list" | "item">;

/** 1行と一覧の高さの既定値 (px)。default.css と同じ。アプリが変えたら測った値を使う。 */
const ITEM = 32;
const HEIGHT = 160;
/** スクロールが止まったとみなすまでの時間 (ミリ秒)。 */
const SETTLE = 150;

/** 候補を回して選ぶ。 */
export const WheelPicker: Component<WheelPickerProps> = (props) => {
	const {
		options, value, onChange, native, disabled, class: given, className, style, onKeyDown,
		...rest
	} = props;
	const items = options.map((item) =>
		typeof item === "string" ? { value: item, label: item } : item);
	const found = items.findIndex((item) => item.value === value);
	const index = Math.max(found, 0);
	const list = useRef<ElementHandle | null>(null);
	const timer = useRef<number | undefined>(undefined);
	const [row, setRow] = useState(ITEM);
	const [tall, setTall] = useState(HEIGHT);
	/** 選んでいる行を中央に置くための、上下の空き。 */
	const pad = Math.max((tall - row) / 2, 0);
	const resized = row !== ITEM || tall !== HEIGHT;
	const top = useRef(index * ITEM);
	const dragging = useRef(false);
	/** 止まるたびに進め、アプリが値を変えなかったときも元の行へ戻す。 */
	const [turn, setTurn] = useState(0);
	// 最初の位置だけを属性で渡し、後は `scrollTo` で動かす。
	const [start] = useState(index * ITEM);

	const choose = (next: number): void => {
		const item = items[Math.min(Math.max(next, 0), items.length - 1)];

		if (item && item.value !== value && !disabled) {
			onChange?.(item.value);
		}
	};
	// 止まるのを待つ間に値や関数が変わるので、時間が来たときの最新のものを使う。
	const latest = useRef(choose);

	latest.current = choose;
	const measured = useRef(row);

	measured.current = row;

	const stop = (): void => {
		if (timer.current !== undefined) {
			clock.clearTimeout(timer.current);
			timer.current = undefined;
		}
	};
	const settle = (): void => {
		stop();

		// 指定済みの行への移動が完了した通知では、同じ行への移動を予約しない。
		if (found >= 0 && top.current === index * row) {
			return;
		}

		timer.current = clock.setTimeout(() => {
			timer.current = undefined;
			latest.current(Math.round(top.current / measured.current));
			setTurn((count) => count + 1);
		}, SETTLE);
	};

	useEffect(() => stop, []);
	useEffect(() => {
		// 待ち時間にアプリが別の行を選んだら、古い停止位置を送り返さない。
		stop();
		list.current?.scrollTo({ y: index * row, animated: true });
	}, [index, items.length, turn, row]);

	const system = nativeControl(native, "wheel", {
		value: found < 0 ? undefined : found,
		items: items.map((item) => item.label),
		disabled: disabled === true,
	}, (event) => {
		if (event.value !== undefined) {
			// OS の輪に操作が戻ったら、代替表示の保留中の選択を取り消す。
			if (timer.current !== undefined) {
				stop();
				setTurn((count) => count + 1);
			}

			choose(event.value);
		}
	});

	const rows = items.map((item, at): VNode => jsx("view", {
		class: at === found ? "ruvo-wheel-item ruvo-checked" : "ruvo-wheel-item",
		tabIndex: -1,
		onPress: () => choose(at),
		onLayout: at === 0
			? (event: LayoutEvent) => event.height > 0 && setRow(event.height)
			: undefined,
		children: jsx("text", { children: item.label }),
	}, item.value));

	/** 上下の矢印で1つずつ、PageUp と PageDown で5つずつ、Home と End で端へ移る。 */
	const press = (event: KeyEvent): void => {
		onKeyDown?.(event);

		const moves: Record<string, number> = {
			ArrowUp: index - 1,
			ArrowDown: index + 1,
			PageUp: index - 5,
			PageDown: index + 5,
			Home: 0,
			End: items.length - 1,
		};
		const next = moves[event.key];

		if (next !== undefined && !disabled) {
			event.preventDefault();
			choose(next);
		}
	};

	return withoutTabScroll(jsx("view", {
		role: "spinbutton",
		"aria-valuenow": index,
		"aria-valuetext": items[found]?.label,
		tabIndex: disabled ? -1 : 0,
		disabled,
		...rest,
		...system?.props,
		class: [
			"ruvo-wheel", system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		onKeyDown: press,
		children: [
			jsx("view", {
				class: "ruvo-wheel-band",
				style: resized ? { top: `${pad}px`, height: `${row}px` } : undefined,
			}),
			jsx(ScrollView, {
				class: "ruvo-wheel-list",
				ref: list,
				scrollEnabled: !disabled,
				showsVerticalScrollIndicator: false,
				snapToInterval: row,
				onLayout: (event: LayoutEvent) => event.height > 0 && setTall(event.height),
				contentOffset: { y: start },
				onScroll: (event: ScrollEvent) => {
					top.current = event.top;

					if (!dragging.current) {
						settle();
					}
				},
				onScrollBeginDrag: () => {
					dragging.current = true;
					stop();
				},
				onScrollEndDrag: () => {
					dragging.current = false;
					settle();
				},
				children: [
					jsx("view", {
						class: "ruvo-wheel-pad",
						style: resized ? { height: `${pad}px` } : undefined,
					}, "before"),
					...rows,
					jsx("view", {
						class: "ruvo-wheel-pad",
						style: resized ? { height: `${pad}px` } : undefined,
					}, "after"),
				],
			}),
		],
	}));
};

withParts(WheelPicker, {
	band: "ruvo-wheel-band",
	list: "ruvo-wheel-list",
	item: "ruvo-wheel-item",
}, true);
