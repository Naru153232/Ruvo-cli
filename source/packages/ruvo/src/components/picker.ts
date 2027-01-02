// 仕様書12章の、候補から選ぶ部品。選んだ値はアプリが持ち、一覧の開閉だけを部品が持つ。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { Platform } from "ruvo/environment";
import { useMenu } from "ruvo/context-menu";
import { CALENDAR_PARTS, DateDisplay, LIST_PARTS, POPUP_PARTS } from "ruvo/date-display";
import type { CalendarPart, ListPart, PickerDisplay, PopupPart } from "ruvo/date-display";
import { useAnchor } from "ruvo/menu-layout";
import { dayText, isDay } from "ruvo/month-grid";
import { nativeControl } from "ruvo/native-control";
import { hasDialog, hasTimeSteps, openDialog } from "ruvo/native-dialog";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child,
	Component,
	ElementProps,
	Style,
	VNode,
} from "ruvo/jsx-runtime";
import { builtinLabel, systemLocale } from "ruvo/locale";
import { styleText } from "ruvo/props";
import { useEffect, useRef } from "ruvo/state";

type ViewProps = ElementProps["view"];

export type Option = { value: string; label: string; disabled?: boolean };

export type SelectProps = ViewProps & {
	options: readonly Option[];
	value?: string;
	onChange?: (value: string) => void;
	/** `onChange` と同じ。React Native の名前。 */
	onValueChange?: (value: string) => void;
	/** 値がないときに表示する文字。 */
	placeholder?: string;
	/** 一覧を開いたときと閉じたときに呼ぶ。 */
	onOpen?: () => void;
	onClose?: () => void;
	/** 一覧の行すべてに足すスタイル。指定すると、OS のメニューではなく Ruvo が描く。 */
	itemStyle?: Style;
	/** `false` で、OS のメニューがあっても Ruvo が描く。 */
	native?: boolean;
	/** `"menu"` で、OS の選択欄があればそれを使う。なければ省略したときと同じ。 */
	display?: "menu";
} & Parts<"trigger" | "overlay" | "list" | "option">;

export type TabsProps = ViewProps & {
	items: readonly Option[];
	value: string;
	onChange?: (value: string) => void;
	/** `onChange` と同じ。 */
	onValueChange?: (value: string) => void;
	/** 見出しすべてに足すスタイル。 */
	tabStyle?: Style;
	/** 選んでいる見出しに、`tabStyle` の後で足すスタイル。 */
	activeTabStyle?: Style;
} & Parts<"list" | "tab" | "panel">;

export type TimePickerProps = ViewProps & {
	/** `HH:MM`。 */
	value?: string;
	onChange?: (value: string) => void;
	/** `onChange` と同じ。 */
	onValueChange?: (value: string) => void;
	/** 分の候補の間隔。 */
	minuteStep?: number;
	/** `minuteStep` と同じ。両方あれば `minuteStep` を使う。 */
	minuteInterval?: number;
	/** `false` で、OS の選択画面があっても Ruvo が描く。 */
	native?: boolean;
	/** 欄の見せ方。省略すると、OS の選択画面か時と分の一覧を開く欄。 */
	display?: PickerDisplay;
} & Parts<PopupPart | ListPart>;

export type DatePickerProps = ViewProps & {
	/** `YYYY-MM-DD`。 */
	value?: string;
	onChange?: (value: string) => void;
	/** `onChange` と同じ。 */
	onValueChange?: (value: string) => void;
	minYear?: number;
	maxYear?: number;
	/** 選べる最初と最後の日。`YYYY-MM-DD` か `Date`(端末の地域の日付)。 */
	minimumDate?: string | Date;
	maximumDate?: string | Date;
	/** `false` で、OS の選択画面があっても Ruvo が描く。 */
	native?: boolean;
	/** 欄の見せ方。省略すると、OS の選択画面か年月日の一覧を開く欄。 */
	display?: PickerDisplay;
} & Parts<CalendarPart | PopupPart | ListPart>;

export type MonthPickerProps = ViewProps & {
	/** `YYYY-MM`。 */
	value?: string;
	onChange?: (value: string) => void;
	/** `onChange` と同じ。 */
	onValueChange?: (value: string) => void;
	minYear?: number;
	maxYear?: number;
	/** 選べる最初と最後の月。`YYYY-MM`、`YYYY-MM-DD`、`Date` のどれか。 */
	minimumDate?: string | Date;
	maximumDate?: string | Date;
	disabled?: boolean;
	/** `false` で、OS の部品があっても Ruvo が描く。 */
	native?: boolean;
	/** `compact` は押すと回す一覧を開く欄、`wheel` はその場の回す一覧。 */
	display?: "compact" | "wheel";
} & Parts<PopupPart>;

/** 既定のクラスをアプリのクラスの前に付けて View を作る。 */
function view(name: string, props: ViewProps): VNode {
	const { class: given, className, ...rest } = props;
	const names = [name, className ?? given].filter(Boolean).join(" ");

	return jsx("view", { ...rest, class: names });
}

/** 押すと一覧を画面に重ねて開き、1つを選ぶ。 */
export const Select: Component<SelectProps> = (props) => {
	const {
		options,
		value,
		onChange,
		onValueChange,
		onOpen,
		onClose,
		itemStyle,
		placeholder,
		native,
		display,
		disabled,
		...rest
	} = props;
	const { anchor, attach, measure, cancel } = useAnchor();
	const selected = options.find((option) => option.value === value);

	/** 選んだ値を知らせる。 */
	const choose = (next: string): void => {
		onChange?.(next);
		onValueChange?.(next);
	};

	// 開閉、配置、OS のメニューは ContextMenu の dropdown と共通にし、行の見た目だけを変える。
	const { drop, close, dismiss, isOpen, menu } = useMenu({
		items: options.map((option) => ({
			label: option.label,
			disabled: option.disabled,
			checked: option.value === value,
			onPress: () => choose(option.value),
		})),
		onOpen,
		onClose,
		// OS のメニューは行ごとのスタイルを表せない。
		native: itemStyle === undefined ? native : false,
	}, anchor, {
		panelClass: "ruvo-select-list",
		row: (item, index, press) => {
			const option = options[index]!;

			return jsx(
				"button",
				{
					class: item.checked ? "ruvo-select-option ruvo-checked" : "ruvo-select-option",
					"aria-selected": item.checked,
					disabled: option.disabled,
					style: itemStyle,
					onPress: press,
					children: option.label,
				},
				option.value,
			);
		},
	});

	// 無効になったら閉じる。もう一度使えるようになっても、勝手に開かない。
	useEffect(() => {
		if (disabled) {
			cancel();
			dismiss();
		}
	}, [disabled]);

	// OS の選択欄は、行ごとのスタイルと使えない行を表せない。
	const system = display === "menu" && itemStyle === undefined
		&& !options.some((option) => option.disabled)
		? nativeControl(native, "select", {
			value: selected ? options.indexOf(selected) : undefined,
			items: options.map((option) => option.label),
			placeholder,
			disabled: disabled === true,
		}, (event) => {
			const chosen = event.value === undefined ? undefined : options[event.value];

			if (chosen) {
				choose(chosen.value);
			}
		})
		: undefined;

	const trigger = jsx("button", {
		...system?.props,
		ref: attach,
		class: system ? "ruvo-select-trigger ruvo-native-size" : "ruvo-select-trigger",
		style: system ? styleText(system.size) : undefined,
		"aria-label": props["aria-label"],
		// `aria-label` があると表示の文字は読まれないので、選んだ値を別に伝える。
		"aria-valuetext": selected?.label,
		"aria-expanded": isOpen,
		disabled,
		onPress: () => {
			// OS のメニューが開いている間の押下は、`useMenu` が重ねて開かない。
			if (!close()) {
				measure(drop);
			}
		},
		children: selected?.label ?? placeholder ?? "",
	});

	// 候補を選ぶと一覧が消えるので、フォーカスを開くボタンへ戻してもらう。
	const scope: Record<string, unknown> = { ruvoFocusScope: true };

	// 無効化で閉じる面も残す。外すと終了の通知が届かず、再び有効にしたときに一瞬現れる。
	return view("ruvo-select", { ...rest, ...scope, children: [trigger, menu] });
};

/** `Tabs` の非推奨の警告を出したか。一度だけ知らせる。 */
let warnedTabs = false;

/**
 * 見出しを押して、表示する内容を切り替える。子には選んでいる内容を渡す。
 *
 * @deprecated 次の版で削除します。`Tab.View` と `Tab.Item` を使ってください。
 */
export const Tabs: Component<TabsProps> = (props) => {
	if (!warnedTabs) {
		warnedTabs = true;
		console.warn("Tabs は非推奨で、次の版で削除します。Tab.View と Tab.Item を使ってください。");
	}

	const {
		items,
		value,
		onChange,
		onValueChange,
		tabStyle,
		activeTabStyle,
		children,
		...rest
	} = props;

	/** 見出しの1つ。 */
	const tab = (item: Option): VNode =>
		jsx(
			"button",
			{
				class: item.value === value ? "ruvo-tab ruvo-checked" : "ruvo-tab",
				role: "tab",
				"aria-selected": item.value === value,
				disabled: item.disabled,
				style: item.value === value && activeTabStyle !== undefined
					? [styleText(tabStyle), styleText(activeTabStyle)].filter(Boolean).join("; ")
					: tabStyle,
				onPress: () => {
					onChange?.(item.value);
					onValueChange?.(item.value);
				},
				children: item.label,
			},
			item.value,
		);

	const list = view("ruvo-tab-list", { role: "tablist", children: items.map(tab) });
	const panel = view("ruvo-tab-panel", { children });

	return view("ruvo-tabs", { ...rest, children: [list, panel] });
};

/** `from` から `to` までの整数を、桁をそろえた候補にする。 */
function numbers(from: number, to: number, width: number, step = 1): Option[] {
	const options: Option[] = [];

	for (let number = from; number <= to; number += step) {
		const text = String(number).padStart(width, "0");

		options.push({ value: text, label: text });
	}

	return options;
}

/** 今の値が候補になければ、数の順の位置に加える。数でない値は加えない。 */
function including(options: Option[], value: string | undefined): Option[] {
	if (value === undefined || !/^\d+$/.test(value) || options.some((option) => option.value === value)) {
		return options;
	}

	const after = options.findIndex((option) => Number(option.value) > Number(value));
	const at = after < 0 ? options.length : after;

	return [...options.slice(0, at), { value, label: value }, ...options.slice(at)];
}

/** 名前と読み上げる名前をそろえた、数の選択欄を作る。 */
function part(
	name: string,
	options: Option[],
	value: string | undefined,
	disabled: boolean | undefined,
	native: boolean | undefined,
	onChange: (value: string) => void,
): Child {
	const props = {
		options, value, disabled, native, onChange, placeholder: name, "aria-label": name,
		ruvoInherit: true,
	};

	return jsx(Select, props, name);
}

/** 0 時から 23 時 59 分までの `HH:MM`。 */
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

/** 言語に合わせた書き方にする。Intl のない環境では、値をそのまま見せる。 */
function momentText(kind: "date" | "time" | "month", value: string): string {
	const moment = new Date(kind === "date" ? `${value}T00:00:00Z`
		: kind === "month" ? `${value}-01T00:00:00Z` : `1970-01-01T${value}:00Z`);

	if (typeof Intl === "undefined" || !Intl.DateTimeFormat || Number.isNaN(moment.getTime())) {
		return value;
	}

	const options: Intl.DateTimeFormatOptions = kind === "date" ? { dateStyle: "medium" }
		: kind === "month" ? { year: "numeric", month: "long" } : { timeStyle: "short" };

	return new Intl.DateTimeFormat(systemLocale(), {
		...options, calendar: "gregory", timeZone: "UTC",
	}).format(moment);
}

type MomentProps = ViewProps & {
	kind: "date" | "time" | "month";
	value: string | undefined;
	/** 値がないときに、選択画面で最初に選んでおく値。 */
	initial: string;
	min?: string;
	max?: string;
	step?: number;
	/** 値がないときに見せる文字。 */
	hint: string;
	change: (value: string) => void;
};

/** 今の値を見せて、押すと OS の選択画面を開く欄。 */
const MomentField: Component<MomentProps> = (props) => {
	const { kind, value, initial, min, max, step, hint, change, disabled, ...rest } = props;
	const text = value === undefined ? undefined : momentText(kind, value);
	const latest = useRef(change);
	/** 開いている選択画面を閉じる関数。 */
	const shut = useRef<(() => void) | null>(null);

	latest.current = change;

	// 部品が消えたら、選択画面も残さない。
	useEffect(() => () => shut.current?.(), []);
	// 無効になったら、選んでいる途中の画面を閉じる。
	useEffect(() => {
		if (disabled) {
			shut.current?.();
			shut.current = null;
		}
	}, [disabled]);

	const open = (): void => {
		if (shut.current) {
			return;
		}

		shut.current = openDialog({
			kind,
			title: props["aria-label"],
			buttons: [
				{ label: builtinLabel("cancel"), role: "cancel" }, { label: builtinLabel("done") },
			],
			cancelable: true,
			moment: { value: value ?? initial, min, max, step },
		}, ({ button, text: chosen }) => {
			shut.current = null;

			if (button === 1 && chosen !== "") {
				latest.current(chosen);
			}
		});
	};

	return view("ruvo-picker", {
		...rest,
		"aria-label": undefined,
		children: jsx("button", {
			class: "ruvo-select-trigger",
			"aria-label": props["aria-label"],
			"aria-valuetext": text,
			disabled,
			onPress: open,
			children: text ?? hint,
		}),
	});
};

/** 時と分を選ぶ。 */
export const TimePicker: Component<TimePickerProps> = (props) => {
	const { display, ...given } = props;

	if (display === undefined) {
		return jsx(PlainTime, given);
	}

	const {
		value, onChange, onValueChange, minuteInterval, minuteStep = minuteInterval ?? 1,
		native, disabled, ...rest
	} = given;

	return jsx(DateDisplay, {
		...rest, ruvoInherit: true, mode: "time", display, value, step: minuteStep, native, disabled,
		plain: display === "field" ? jsx(PlainTime, given) : undefined,
		change: (next: string) => {
			onChange?.(next);
			onValueChange?.(next);
		},
	});
};

/** `display` を指定しない時刻の欄。 */
const PlainTime: Component<Omit<TimePickerProps, "display">> = (props) => {
	const {
		value,
		onChange,
		onValueChange,
		minuteInterval,
		minuteStep = minuteInterval ?? 1,
		native,
		disabled,
		...rest
	} = props;
	const change = (next: string) => {
		onChange?.(next);
		onValueChange?.(next);
	};
	const [hour, minute] = value?.split(":") ?? [];
	const step = Number.isInteger(minuteStep) && minuteStep > 0 ? minuteStep : 1;
	// OS の選択画面は、60 を割り切る刻みだけを扱える。
	const stepped = step === 1 || (hasTimeSteps() && step <= 30 && 60 % step === 0);

	if (native !== false && stepped && hasDialog("time") && (value === undefined || TIME.test(value))) {
		return jsx(MomentField, {
			...rest, kind: "time", value, initial: "00:00", step, hint: "HH:mm", disabled, change,
		});
	}

	const children = [
		part("HH", numbers(0, 23, 2), hour, disabled, native, (next) => {
			change(`${next}:${minute ?? "00"}`);
		}),
		part("mm", including(numbers(0, 59, 2, step), minute), minute, disabled, native, (next) => {
			change(`${hour ?? "00"}:${next}`);
		}),
	];

	return view("ruvo-picker", { ...rest, children });
};

/** 年と月の日数に収まる `YYYY-MM-DD` を作る。 */
function date(year: string, month: string, day: string): string {
	const last = new Date(Date.UTC(Number(year), Number(month), 0)).getUTCDate();
	const clamped = String(Math.min(Number(day), last)).padStart(2, "0");

	return `${year}-${month}-${clamped}`;
}

/** 年、月、日を選ぶ。 */
export const DatePicker: Component<DatePickerProps> = (props) => {
	const { display, ...given } = props;

	if (display === undefined) {
		return jsx(PlainDate, given);
	}

	const {
		value, onChange, onValueChange, minYear, maxYear, minimumDate, maximumDate, native,
		disabled, ...rest
	} = given;

	return jsx(DateDisplay, {
		...rest, ruvoInherit: true, mode: "date", display, value, minYear, maxYear, native, disabled,
		min: dayText(minimumDate) ?? (minYear === undefined ? undefined : `${minYear}-01-01`),
		max: dayText(maximumDate) ?? (maxYear === undefined ? undefined : `${maxYear}-12-31`),
		plain: display === "field" ? jsx(PlainDate, given) : undefined,
		change: (next: string) => {
			onChange?.(next);
			onValueChange?.(next);
		},
	});
};

/** `display` を指定しない日付の欄。 */
const PlainDate: Component<Omit<DatePickerProps, "display">> = (props) => {
	const {
		value,
		onChange,
		onValueChange,
		minYear,
		maxYear,
		minimumDate,
		maximumDate,
		native,
		disabled,
		...rest
	} = props;
	const lowest = dayText(minimumDate);
	const highest = dayText(maximumDate);
	const [year, month, day] = value?.split("-") ?? [];
	const current = new Date().getFullYear();
	const lowestYear = lowest === undefined ? undefined : Number(lowest.slice(0, 4));
	const highestYear = highest === undefined ? undefined : Number(highest.slice(0, 4));
	const first = Math.max(minYear ?? lowestYear ?? current - 100, lowestYear ?? -Infinity);
	const last = Math.min(maxYear ?? highestYear ?? current + 10, highestYear ?? Infinity);
	const fallback = String(Math.min(Math.max(current, first), last));
	const days = new Date(Date.UTC(Number(year ?? fallback), Number(month ?? "01"), 0));
	/** 選べる期間に収めて知らせる。`YYYY-MM-DD` は文字の順が日付の順になる。 */
	const change = (next: string) => {
		const early = lowest !== undefined && next < lowest ? lowest : next;
		const inside = highest !== undefined && early > highest ? highest : early;

		onChange?.(inside);
		onValueChange?.(inside);
	};

	if (native !== false && hasDialog("date") && (value === undefined || isDay(value))) {
		const from = lowest ?? `${String(first).padStart(4, "0")}-01-01`;
		const to = highest ?? `${String(last).padStart(4, "0")}-12-31`;

		// 範囲が逆のときは OS に渡せないので、Ruvo が描く。
		if (isDay(from) && isDay(to) && from <= to) {
			return jsx(MomentField, {
				...rest, kind: "date", value, initial: dayText(new Date())!,
				// 手動の一覧だけに使う便宜上の年数で OS の候補を制限しない。
				min: lowest !== undefined || minYear !== undefined ? from : undefined,
				max: highest !== undefined || maxYear !== undefined ? to : undefined,
				hint: "YYYY-MM-DD", disabled, change,
			});
		}
	}

	const children = [
		part("YYYY", including(numbers(first, last, 4), year), year, disabled, native, (next) => {
			change(date(next, month ?? "01", day ?? "01"));
		}),
		part("MM", numbers(1, 12, 2), month, disabled, native, (next) => {
			change(date(year ?? fallback, next, day ?? "01"));
		}),
		part("DD", numbers(1, days.getUTCDate(), 2), day, disabled, native, (next) => {
			change(date(year ?? fallback, month ?? "01", next));
		}),
	];

	return view("ruvo-picker", { ...rest, children });
};

/** `YYYY-MM-DD` や `Date` の指定を `YYYY-MM` にそろえる。 */
function monthText(value: string | Date | undefined): string | undefined {
	return dayText(value)?.slice(0, 7);
}

/** 年と月を回して選ぶ。 */
export const MonthPicker: Component<MonthPickerProps> = (props) => {
	const {
		value, onChange, onValueChange, minYear, maxYear, minimumDate, maximumDate, native,
		disabled, display, ...rest
	} = props;
	const min = monthText(minimumDate)
		?? (minYear === undefined ? undefined : `${String(minYear).padStart(4, "0")}-01`);
	const max = monthText(maximumDate)
		?? (maxYear === undefined ? undefined : `${String(maxYear).padStart(4, "0")}-12`);
	/** 選べる期間に収めて知らせる。`YYYY-MM` は文字の順が月の順になる。 */
	const change = (next: string): void => {
		const early = min !== undefined && next < min ? min : next;
		const inside = max !== undefined && early > max ? max : early;

		onChange?.(inside);
		onValueChange?.(inside);
	};
	const valid = value === undefined || isDay(`${value}-01`);
	const ordered = min === undefined || max === undefined || min <= max;

	// 見せ方の指定がなく、OS の年月の画面があれば、`TimePicker` と同じく下から出す。
	if (display === undefined && native !== false && hasDialog("month") && valid && ordered) {
		return jsx(MomentField, {
			...rest, kind: "month", value, initial: monthText(new Date())!, min, max,
			hint: "YYYY-MM", disabled, change,
		});
	}

	return jsx(DateDisplay, {
		...rest, ruvoInherit: true, mode: "month", display: display ?? "compact", value,
		minYear, maxYear, min, max, native, disabled, change,
	});
};

/** iOS では開く欄を Ruvo が描き、選択画面だけを UIKit に任せられる。 */
export function keepPickerDialog(props: VNode["props"], parts: readonly string[]): boolean {
	if (Platform.os !== "ios" || props.display !== undefined) {
		return false;
	}

	if (!hasDialog("date") && !hasDialog("time") && !hasDialog("month")) {
		return false;
	}

	// 既定の表示には輪の帯がない。候補の一覧などを装飾したときは従来どおり Ruvo が描く。
	return parts.every((name) =>
		name === "ruvo-select-trigger" || name === "ruvo-wheel-band");
}

withParts(Select, {
	trigger: "ruvo-select-trigger",
	overlay: "ruvo-menu-overlay",
	list: "ruvo-select-list",
	option: "ruvo-select-option",
}, true);
withParts(Tabs, { list: "ruvo-tab-list", tab: "ruvo-tab", panel: "ruvo-tab-panel" });
withParts(TimePicker, { ...POPUP_PARTS, ...LIST_PARTS }, true, keepPickerDialog);
withParts(DatePicker, {
	...CALENDAR_PARTS, ...POPUP_PARTS, ...LIST_PARTS,
}, true, keepPickerDialog);
withParts(MonthPicker, { ...POPUP_PARTS }, true, keepPickerDialog);
