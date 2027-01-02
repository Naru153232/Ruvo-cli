// 日付と時刻の `display` の見せ方。OS の部品がなければ、暦と回す一覧を Ruvo が描く。
// DatePicker、TimePicker、DateTimePicker が使い、アプリは直接使わない。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts as PartProps } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { systemLocale } from "ruvo/locale";
import { addMonths, dayText, isDay, monthLength, MonthGrid } from "ruvo/month-grid";
import { nativeControl } from "ruvo/native-control";
import { Popover } from "ruvo/popover";
import { styleText } from "ruvo/props";
import { useEffect, useState } from "ruvo/state";
import { WheelPicker } from "ruvo/wheel-picker";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;

/** 暦の部分と、そのクラス。 */
export const CALENDAR_PARTS = {
	head: "ruvo-calendar-head",
	title: "ruvo-calendar-title",
	turn: "ruvo-calendar-turn",
	weekday: "ruvo-calendar-weekday",
	week: "ruvo-calendar-week",
	day: "ruvo-calendar-day",
};

/** 欄と、開く面と、回す一覧の部分。 */
export const POPUP_PARTS = {
	trigger: "ruvo-select-trigger",
	overlay: "ruvo-menu-overlay",
	panel: "ruvo-popover",
	wheels: "ruvo-wheels",
	wheel: "ruvo-wheel",
	band: "ruvo-wheel-band",
	wheelList: "ruvo-wheel-list",
	item: "ruvo-wheel-item",
};

/** OS の選択画面がないときに開く、候補の一覧の部分。 */
export const LIST_PARTS = {
	list: "ruvo-select-list",
	option: "ruvo-select-option",
};

export type CalendarPart = keyof typeof CALENDAR_PARTS;
export type PopupPart = keyof typeof POPUP_PARTS;
export type ListPart = keyof typeof LIST_PARTS;

/** `compact` は押すと開く欄、`graphical` は暦、`wheel` は回す一覧、`field` は OS の入力欄。 */
export type PickerDisplay = "compact" | "graphical" | "wheel" | "field";

export type DateDisplayProps = ViewProps & {
	mode: "date" | "time" | "datetime" | "month";
	display: PickerDisplay;
	value: string | undefined;
	/** 日付の範囲。`mode` と同じ形の文字。 */
	min?: string;
	max?: string;
	/** 分の間隔。 */
	step?: number;
	minYear?: number;
	maxYear?: number;
	disabled?: boolean;
	native?: boolean;
	change: (value: string) => void;
	/** `field` の OS の部品がないときに見せる要素。 */
	plain?: Child;
} & PartProps<CalendarPart | PopupPart | ListPart>;

type Parts = { day: string; hour: string; minute: string };

const TIME = /^([01]\d|2[0-3]):([0-5]\d)$/;

/** 値を日と時と分に分ける。欠けている部分は今日と 0 時にする。 */
function split(mode: DateDisplayProps["mode"], value: string | undefined): Parts {
	const [first = "", second = ""] = (value ?? "").split("T");
	const full = mode === "month" ? `${first}-01` : first;
	const day = mode !== "time" && isDay(full) ? full : dayText(new Date())!;
	const time = TIME.exec(mode === "time" ? first : second);

	return { day, hour: time?.[1] ?? "00", minute: time?.[2] ?? "00" };
}

/** `from` から `to` までの整数を、桁をそろえた文字にする。 */
function numbers(from: number, to: number, width: number, step = 1): string[] {
	const list: string[] = [];

	for (let number = from; number <= to; number += step) {
		list.push(String(number).padStart(width, "0"));
	}

	return list;
}

/** 年、月、日の回す一覧。`month` では日を出さない。 */
function dateWheels(props: DateDisplayProps, day: string, pick: (day: string) => void): VNode {
	const { min, max, minYear, maxYear, disabled } = props;
	const current = new Date().getFullYear();
	const lowest = min === undefined ? undefined : Number(min.slice(0, 4));
	const highest = max === undefined ? undefined : Number(max.slice(0, 4));
	const first = Math.max(minYear ?? lowest ?? current - 100, lowest ?? 1);
	const last = Math.max(Math.min(maxYear ?? highest ?? current + 10, highest ?? 9999), first);
	const [year = "", month = "", date = ""] = day.split("-");
	// 年月をその場で回すときは、OS の輪も使う。開いた面の中は Ruvo が描く。
	const native = props.mode === "month" && props.display === "wheel" ? props.native : false;
	const wheel = (name: string, options: string[], value: string, set: (value: string) => void) =>
		jsx(WheelPicker, {
			options, value, disabled, native, onChange: set, "aria-label": name, ruvoInherit: true,
		}, name);

	return jsx("view", {
		class: "ruvo-wheels",
		children: [
			wheel("YYYY", numbers(first, last, 4), year, (next) => {
				pick(addMonths(day, (Number(next) - Number(year)) * 12));
			}),
			wheel("MM", numbers(1, 12, 2), month, (next) => {
				pick(addMonths(day, Number(next) - Number(month)));
			}),
			props.mode === "month" ? null : wheel(
				"DD", numbers(1, monthLength(Number(year), Number(month) - 1), 2), date,
				(next) => pick(`${year}-${month}-${next}`),
			),
		],
	});
}

/** 時と分の回す一覧。刻みにない今の分も候補にする。 */
function timeWheels(props: DateDisplayProps, at: Parts, pick: (at: Parts) => void): VNode {
	const { step = 1, disabled } = props;
	const unit = Number.isInteger(step) && step > 0 ? step : 1;
	const minutes = numbers(0, 59, 2, unit);

	if (!minutes.includes(at.minute)) {
		minutes.push(at.minute);
		minutes.sort();
	}

	const wheel = (name: string, options: string[], value: string, set: (value: string) => void) =>
		jsx(WheelPicker, {
			options, value, disabled, native: false, onChange: set, "aria-label": name, ruvoInherit: true,
		}, name);

	return jsx("view", {
		class: "ruvo-wheels",
		children: [
			wheel("HH", numbers(0, 23, 2), at.hour, (hour) => pick({ ...at, hour })),
			wheel("mm", minutes, at.minute, (minute) => pick({ ...at, minute })),
		],
	});
}

/** 暦か回す一覧を、`mode` に合わせて並べる。 */
function body(props: DateDisplayProps, wheels: boolean): VNode {
	const { mode, value, min, max, disabled, change } = props;
	const at = split(mode, value);
	const emit = (next: Parts): void => {
		const time = `${next.hour}:${next.minute}`;
		const text = mode === "date" ? next.day
			: mode === "month" ? next.day.slice(0, 7)
			: mode === "time" ? time : `${next.day}T${time}`;
		const early = min !== undefined && text < min ? min : text;

		change(max !== undefined && early > max ? max : early);
	};
	const pickDay = (day: string) => emit({ ...at, day });
	const spinning = wheels || mode === "month";
	const calendar = mode === "time" ? null : spinning ? dateWheels(props, at.day, pickDay) : jsx(
		MonthGrid,
		{
			selected: value === undefined ? [] : [at.day],
			min: min?.slice(0, 10),
			max: max?.slice(0, 10),
			disabled,
			onPick: pickDay,
		},
	);

	return jsx("view", {
		class: "ruvo-date-body",
		children: [
			calendar, mode === "date" || mode === "month" ? null : timeWheels(props, at, emit),
		],
	});
}

/** 言語に合わせた値の書き方。Intl のない環境では値のまま。 */
function shown(mode: DateDisplayProps["mode"], value: string): string {
	const full = mode === "time" ? `1970-01-01T${value}`
		: mode === "date" ? `${value}T00:00`
		: mode === "month" ? `${value}-01T00:00` : value;
	const moment = new Date(`${full}Z`);

	if (typeof Intl === "undefined" || !Intl.DateTimeFormat || Number.isNaN(moment.getTime())) {
		return value;
	}

	const options: Intl.DateTimeFormatOptions = mode === "date"
		? { dateStyle: "medium" }
		: mode === "month" ? { year: "numeric", month: "long" }
		: mode === "time" ? { timeStyle: "short" } : { dateStyle: "medium", timeStyle: "short" };

	return new Intl.DateTimeFormat(systemLocale(), {
		...options, calendar: "gregory", timeZone: "UTC",
	}).format(moment);
}

/** 面を開いている間だけ、暦や時分の候補を用意する。閉じる途中も面と一緒に残す。 */
const CompactBody: Component<DateDisplayProps> = (props) => body(props, props.mode === "time");

/** 今の値の欄を押すと、要素のそばに暦か回す一覧を開く。 */
const Compact: Component<DateDisplayProps> = (props) => {
	const { mode, value, disabled } = props;
	const [open, setOpen] = useState(false);
	const hint = mode === "date" ? "YYYY-MM-DD" : mode === "month" ? "YYYY-MM"
		: mode === "time" ? "HH:mm" : "YYYY-MM-DD HH:mm";
	const text = value === undefined ? undefined : shown(mode, value);

	// 無効になったら閉じる。もう一度使えるようになっても、勝手に開かない。
	useEffect(() => {
		if (disabled) {
			setOpen(false);
		}
	}, [disabled]);

	return jsx(Popover, {
		ruvoInherit: true,
		visible: open && !disabled,
		onClose: () => setOpen(false),
		panelClass: "ruvo-picker-panel",
		content: jsx(CompactBody, props),
		children: jsx("button", {
			class: "ruvo-select-trigger",
			"aria-label": props["aria-label"],
			"aria-valuetext": text,
			"aria-expanded": open,
			disabled,
			onPress: () => setOpen(true),
			children: text ?? hint,
		}),
	});
};

/** `display` に合わせて OS の部品か Ruvo の描画を見せる。 */
export const DateDisplay: Component<DateDisplayProps> = (props) => {
	const {
		mode, display, value, min, max, step, minYear, maxYear, disabled, native, change, plain,
		class: given, className, style, ...rest
	} = props;
	// 年月には埋め込む OS の部品がない。中の輪が OS の部品を使う。
	const system = nativeControl(mode === "month" ? false : native, mode === "month" ? "date" : mode, {
		variant: display,
		text: value ?? "",
		min,
		max,
		step,
		disabled: disabled === true,
	}, (event) => {
		if (event.text) {
			change(event.text);
		}
	});

	if (display === "field" && !system) {
		return jsx("view", { ...rest, class: className ?? given, style, children: plain });
	}

	const child = display === "compact"
		? jsx(Compact, { ...props, key: undefined })
		: display === "field" ? plain : body(props, display === "wheel" || mode === "time");

	return jsx("view", {
		...rest,
		"aria-label": display === "compact" ? undefined : rest["aria-label"],
		role: display === "compact" ? undefined : "group",
		...system?.props,
		class: [
			`ruvo-date ruvo-date-${display}`, system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		children: child,
	});
};

withParts(DateDisplay, { ...CALENDAR_PARTS, ...POPUP_PARTS, ...LIST_PARTS }, true);
