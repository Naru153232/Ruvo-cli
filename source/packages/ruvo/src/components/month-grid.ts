// 月の暦と、日付の文字の計算。DatePicker などが使う共通の部品で、アプリは直接使わない。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementHandle, ElementProps, KeyEvent, VNode } from "ruvo/jsx-runtime";
import { builtinLabel, systemLocale } from "ruvo/locale";
import { useEffect, useMemo, useRef, useState } from "ruvo/state";

type ViewProps = ElementProps["view"];

export type MonthGridProps = Omit<ViewProps, "children" | "onChange"> & {
	/** 選んでいる日 (`YYYY-MM-DD`)。 */
	selected: readonly string[];
	/** 選べる最初と最後の日。 */
	min?: string;
	max?: string;
	disabled?: boolean;
	/** 日を何日でも選べる暦。 */
	multiple?: boolean;
	/** 利用者が日を押すか、Enter で選んだ。 */
	onPick: (day: string) => void;
};

/** 協定世界時の年月日から `YYYY-MM-DD` を作る。月と日の繰り上がりは `Date` に任せる。 */
function format(year: number, month: number, day: number): string {
	const date = new Date(Date.UTC(2000, 0, 1));

	date.setUTCFullYear(year, month, day);
	return date.toISOString().slice(0, 10);
}

/** 年、月 (0 から)、日に分ける。 */
function parts(day: string): [number, number, number] {
	const [year, month, date] = day.split("-").map(Number);

	return [year!, month! - 1, date!];
}

/** その月の日数。 */
export function monthLength(year: number, month: number): number {
	return Number(format(year, month + 1, 0).slice(8));
}

/** 暦にある `YYYY-MM-DD` か。 */
export function isDay(value: string): boolean {
	if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) {
		return false;
	}

	const [year, month, day] = parts(value);

	return year > 0 && format(year, month, day) === value;
}

/** `Date` は端末の地域の日付にする。 */
export function dayText(value: string | Date | undefined): string | undefined {
	if (!(value instanceof Date)) {
		return value;
	}

	const two = (number: number) => String(number).padStart(2, "0");

	return `${value.getFullYear()}-${two(value.getMonth() + 1)}-${two(value.getDate())}`;
}

/** 日を足す。 */
function addDays(day: string, count: number): string {
	const [year, month, date] = parts(day);

	return format(year, month, date + count);
}

/** 月を足す。移った先にない日は、月の最後の日にする。 */
export function addMonths(day: string, count: number): string {
	const [year, month, date] = parts(day);
	const [toYear, toMonth] = parts(format(year, month + count, 1));

	return format(toYear, toMonth, Math.min(date, monthLength(toYear, toMonth)));
}

/** 範囲に収める。`YYYY-MM-DD` は文字の順が日付の順になる。 */
function clamp(day: string, min: string | undefined, max: string | undefined): string {
	const early = min !== undefined && day < min ? min : day;

	return max !== undefined && early > max ? max : early;
}

/** 週の始まりの曜日 (0 は日曜日)。`Intl.Locale` に情報がなければ地域と言語で決める。 */
export function firstWeekday(locale: string | undefined = systemLocale()): number {
	if (locale === undefined) {
		return 0;
	}

	const Locale = typeof Intl === "undefined" ? undefined : (Intl as { Locale?: unknown }).Locale;

	if (typeof Locale === "function") {
		type Info = { firstDay: number };
		const found = new (Locale as new (tag: string) => {
			weekInfo?: Info;
			getWeekInfo?: () => Info;
		})(locale);
		const info = found.getWeekInfo?.() ?? found.weekInfo;

		if (info) {
			// 7 が日曜日。
			return info.firstDay % 7;
		}
	}

	const [language = "", ...rest] = locale.split(/[-_]/);
	const region = rest.find((part) => part.length === 2)?.toUpperCase();

	if (region) {
		if (/^(US|CA|JP|KR|TW|HK|BR|IN|IL|MX|PH|TH|ZA|ID|SA)$/.test(region)) {
			return 0;
		}

		return /^(AE|DZ|EG|IQ|JO|KW|LY|OM|QA|SD|SY)$/.test(region) ? 6 : 1;
	}

	if (language === "ar") {
		return 6;
	}

	return /^(en|ja|ko|pt|he|hi|th|id)$/.test(language) ? 0 : 1;
}

/** 同じ形の日付を続けて書く。Intl のない環境では代わりの文字を返す。 */
function formatter(
	locale: string | undefined, options: Intl.DateTimeFormatOptions,
): (day: string, fallback: string) => string {
	if (typeof Intl === "undefined" || !Intl.DateTimeFormat) {
		return (_, fallback) => fallback;
	}

	const format = new Intl.DateTimeFormat(locale, {
		...options, calendar: "gregory", timeZone: "UTC",
	});

	return (day) => format.format(new Date(`${day}T00:00:00Z`));
}

/** 言語に合わせて日付を書く。Intl のない環境では `fallback` を返す。 */
export function formatDay(
	day: string, options: Intl.DateTimeFormatOptions, fallback: string,
): string {
	return formatter(systemLocale(), options)(day, fallback);
}

type Labels = {
	lead: number;
	title: string;
	weekdays: string[];
	days: { day: string; label: string }[];
};

/** 書式はセルごとに作らず、同じ月の見出し・曜日・日でそれぞれ共有する。 */
function monthLabels(year: number, month: number, locale: string | undefined): Labels {
	const start = firstWeekday(locale);
	const first = format(year, month, 1);
	const lead = (new Date(`${first}T00:00:00Z`).getUTCDay() - start + 7) % 7;
	const title = formatter(locale, { year: "numeric", month: "long" });
	const short = formatter(locale, { weekday: "short" });
	const full = formatter(locale, { dateStyle: "full" });
	const weekdays = Array.from({ length: 7 }, (_, index) => {
		const weekday = (start + index) % 7;

		// 2023-01-01 は日曜日。
		return short(`2023-01-0${weekday + 1}`, String(weekday || 7));
	});
	const days = Array.from({ length: monthLength(year, month) }, (_, index) => {
		const day = format(year, month, index + 1);

		return { day, label: full(day, day) };
	});

	return { lead, title: title(first, first.slice(0, 7)), weekdays, days };
}

/** 前の月と次の月のボタンを持つ、1か月の暦。 */
export const MonthGrid: Component<MonthGridProps> = (props) => {
	const {
		selected, min, max, disabled, multiple, onPick, class: given, className, onKeyDown, ...rest
	} = props;
	const today = dayText(new Date())!;
	const first = selected.find(isDay);
	// 矢印キーで動かす日。この日の月を表示する。
	const [cursor, setCursor] = useState(() => clamp(first ?? today, min, max));
	const days = useRef(new Map<string, ElementHandle>());
	/** キーで動いたあとに、フォーカスも移す。 */
	const follow = useRef(false);
	const shown = useRef(first);

	// アプリが値を別の日に変えたら、その月を見せる。
	useEffect(() => {
		if (!multiple && first !== undefined && first !== shown.current) {
			setCursor(first);
		}

		shown.current = first;
	}, [first]);

	useEffect(() => {
		if (follow.current) {
			follow.current = false;
			days.current.get(cursor)?.focus();
		}
	}, [cursor]);

	const [year, month] = parts(cursor);
	const locale = systemLocale();
	// 今の月だけを覚える。日を選んだり、親を描き直したりしても読み上げを作り直さない。
	const labels = useMemo(() => monthLabels(year, month, locale), [year, month, locale]);
	const { lead, title, weekdays } = labels;
	const length = labels.days.length;
	const move = (next: string): void => setCursor(clamp(next, min, max));
	const blocked = (day: string): boolean =>
		(min !== undefined && day < min) || (max !== undefined && day > max);

	/** 前か次の月へ移るボタン。移る先がすべて範囲の外なら押せない。 */
	const turn = (by: number, mark: string): VNode => jsx("button", {
		class: "ruvo-calendar-turn",
		"aria-label": builtinLabel(by < 0 ? "previousMonth" : "nextMonth"),
		disabled: disabled
			|| (by < 0 ? blocked(format(year, month, 0)) : blocked(format(year, month + 1, 1))),
		onPress: () => move(addMonths(cursor, by)),
		children: mark,
	});

	/** 1日分のボタン。 */
	const cell = (index: number): VNode => {
		const number = index - lead + 1;

		if (number < 1 || number > length) {
			return jsx("view", { class: "ruvo-calendar-blank" }, index);
		}

		const { day, label } = labels.days[number - 1]!;
		const checked = selected.includes(day);
		const names = ["ruvo-calendar-day", checked && "ruvo-checked", day === today && "ruvo-today"];

		return jsx("button", {
			class: names.filter(Boolean).join(" "),
			ref: (element: ElementHandle | null) => {
				if (element) {
					days.current.set(day, element);
				} else {
					days.current.delete(day);
				}
			},
			tabIndex: day === cursor ? 0 : -1,
			"aria-label": label,
			"aria-pressed": checked,
			disabled: disabled || blocked(day),
			onPress: () => {
				// 押した日にフォーカスを移し、続けて矢印キーで動けるようにする。
				follow.current = day !== cursor;
				setCursor(day);
				onPick(day);
			},
			children: String(number),
		}, index);
	};

	const weeks = Array.from({ length: Math.ceil((lead + length) / 7) }, (_, week) =>
		jsx("view", {
			class: "ruvo-calendar-week",
			children: Array.from({ length: 7 }, (_, column) => cell(week * 7 + column)),
		}, week));

	/** 矢印で1日と1週間、Home と End で週の端、PageUp と PageDown で月を移る。 */
	const press = (event: KeyEvent): void => {
		onKeyDown?.(event);

		const column = (lead + parts(cursor)[2] - 1) % 7;
		const moves: Record<string, () => string> = {
			ArrowLeft: () => addDays(cursor, -1),
			ArrowRight: () => addDays(cursor, 1),
			ArrowUp: () => addDays(cursor, -7),
			ArrowDown: () => addDays(cursor, 7),
			Home: () => addDays(cursor, -column),
			End: () => addDays(cursor, 6 - column),
			PageUp: () => addMonths(cursor, event.shiftKey ? -12 : -1),
			PageDown: () => addMonths(cursor, event.shiftKey ? 12 : 1),
		};
		const next = moves[event.key];

		if (next && !disabled) {
			event.preventDefault();
			follow.current = true;
			move(next());
		}
	};

	return jsx("view", {
		role: "grid",
		"aria-label": title,
		...rest,
		class: ["ruvo-calendar", className ?? given].filter(Boolean).join(" "),
		onKeyDown: press,
		children: [
			jsx("view", {
				class: "ruvo-calendar-head",
				children: [
					turn(-1, "‹"),
					jsx("text", { class: "ruvo-calendar-title", children: title }),
					turn(1, "›"),
				],
			}),
			jsx("view", {
				class: "ruvo-calendar-week",
				"aria-hidden": true,
				children: weekdays.map((name, index) =>
					jsx("text", { class: "ruvo-calendar-weekday", children: name }, index)),
			}),
			...weeks,
		],
	});
};
