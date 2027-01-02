// 日付と時刻をまとめて選ぶ部品と、日を何日でも選ぶ部品。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { CALENDAR_PARTS, DateDisplay, LIST_PARTS, POPUP_PARTS } from "ruvo/date-display";
import type { CalendarPart, ListPart, PickerDisplay, PopupPart } from "ruvo/date-display";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps } from "ruvo/jsx-runtime";
import { dayText, isDay, MonthGrid } from "ruvo/month-grid";
import { nativeControl } from "ruvo/native-control";
import { DatePicker, keepPickerDialog, TimePicker } from "ruvo/picker";
import { styleText } from "ruvo/props";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;

export type DateTimePickerProps = ViewProps & {
	/** `YYYY-MM-DDTHH:MM`。 */
	value?: string;
	onChange?: (value: string) => void;
	/** 省略すると、日付の欄と時刻の欄を横に並べる。 */
	display?: PickerDisplay;
	/** 選べる最初と最後。`YYYY-MM-DD`、`YYYY-MM-DDTHH:MM`、`Date` のどれか。 */
	minimumDate?: string | Date;
	maximumDate?: string | Date;
	/** 分の候補の間隔。 */
	minuteStep?: number;
	disabled?: boolean;
	/** `false` で、OS の部品があっても Ruvo が描く。 */
	native?: boolean;
} & Parts<CalendarPart | PopupPart | ListPart>;

export type MultiDatePickerProps = ViewProps & {
	/** 選んでいる日 (`YYYY-MM-DD`)。 */
	value: readonly string[];
	/** 日を押すたびに、古い日から並べた全部の日を受け取る。 */
	onChange?: (value: string[]) => void;
	minimumDate?: string | Date;
	maximumDate?: string | Date;
	disabled?: boolean;
	/** `false` で、OS の部品があっても Ruvo が描く。 */
	native?: boolean;
} & Parts<CalendarPart>;

/** 範囲の指定を `YYYY-MM-DDTHH:MM` にそろえる。日だけなら、その日の初めか終わり。 */
function edge(value: string | Date | undefined, time: string): string | undefined {
	if (value instanceof Date) {
		const two = (number: number) => String(number).padStart(2, "0");

		return `${dayText(value)}T${two(value.getHours())}:${two(value.getMinutes())}`;
	}

	return value === undefined || value.includes("T") ? value : `${value}T${time}`;
}

/** 日付と時刻を選ぶ。 */
export const DateTimePicker: Component<DateTimePickerProps> = (props) => {
	const {
		value, onChange, display, minimumDate, maximumDate, minuteStep, disabled, native,
		class: given, className, ...rest
	} = props;
	const min = edge(minimumDate, "00:00");
	const max = edge(maximumDate, "23:59");
	const change = (next: string): void => onChange?.(next);

	if (display !== undefined) {
		return jsx(DateDisplay, {
			...rest, ruvoInherit: true, class: className ?? given, mode: "datetime", display, value, min, max,
			step: minuteStep, disabled, native, change,
			// 対応する入力欄がない場合は表示指定を外した二つの欄を使う。id や ref は外側だけに付ける。
			plain: display === "field" ? jsx(DateTimePicker, {
				value, minimumDate: min, maximumDate: max, minuteStep, disabled, native,
				onChange, ruvoInherit: true,
			}) : undefined,
		});
	}

	const [day, time] = value?.split("T") ?? [];
	/** 範囲に収めて知らせる。 */
	const emit = (next: string): void => {
		const early = min !== undefined && next < min ? min : next;

		change(max !== undefined && early > max ? max : early);
	};

	return jsx("view", {
		role: "group",
		...rest,
		class: ["ruvo-date-time", className ?? given].filter(Boolean).join(" "),
		children: [
			jsx(DatePicker, {
				value: day, minimumDate: min?.slice(0, 10), maximumDate: max?.slice(0, 10),
				disabled, native, ruvoInherit: true,
				onChange: (next: string) => emit(`${next}T${time ?? "00:00"}`),
			}),
			jsx(TimePicker, {
				value: time, minuteStep, disabled, native, ruvoInherit: true,
				onChange: (next: string) => emit(`${day ?? dayText(new Date())}T${next}`),
			}),
		],
	});
};

/** 暦で、日を何日でも選ぶ。 */
export const MultiDatePicker: Component<MultiDatePickerProps> = (props) => {
	const {
		value, onChange, minimumDate, maximumDate, disabled, native, class: given, className, style,
		...rest
	} = props;
	const min = dayText(minimumDate);
	const max = dayText(maximumDate);
	const days = value.filter(isDay);
	const change = (next: readonly string[]): void => onChange?.([...new Set(next)].sort());
	const system = nativeControl(native, "days", {
		text: days.join(","),
		min,
		max,
		disabled: disabled === true,
	}, (event) => {
		if (event.text !== undefined) {
			change(event.text.split(",").filter(isDay));
		}
	});

	return jsx("view", {
		role: "group",
		...rest,
		...system?.props,
		class: [
			"ruvo-date ruvo-date-graphical", system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		children: jsx(MonthGrid, {
			selected: days,
			min,
			max,
			disabled,
			multiple: true,
			onPick: (day: string) => {
				change(days.includes(day) ? days.filter((item) => item !== day) : [...days, day]);
			},
		}),
	});
};

withParts(DateTimePicker, {
	...CALENDAR_PARTS, ...POPUP_PARTS, ...LIST_PARTS,
}, true, keepPickerDialog);
withParts(MultiDatePicker, CALENDAR_PARTS, true);
