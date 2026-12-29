// カレンダーの予定とリマインダー (iOS の EventKit)。Android は予定だけを扱う。
import { callNative, fromMillis, mapTask, nativeAvailable, toMillis } from "ruvo/native";
import { DeviceError, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

/** writeOnly は予定の追加だけを許された状態 (iOS 17 以降)。 */
export type CalendarPermission = "notDetermined" | "restricted" | "denied" | "authorized" | "writeOnly";
export type CalendarEntity = "event" | "reminder";

export type CalendarInfo = { id: string; title: string; color: string; writable: boolean; isDefault: boolean };

export type CalendarEvent = {
	id: string;
	calendarId: string;
	title: string;
	start: Date;
	end: Date;
	allDay: boolean;
	location: string | null;
	notes: string | null;
	url: string | null;
};

export type EventInput = {
	title?: string;
	start?: Date | number;
	end?: Date | number;
	allDay?: boolean;
	location?: string;
	notes?: string;
	url?: string;
	calendarId?: string;
	/** 開始の何分前に知らせるか。 */
	alarms?: number[];
};

export type Reminder = {
	id: string;
	calendarId: string;
	title: string;
	due: Date | null;
	completed: boolean;
	completedAt: Date | null;
	priority: number;
	notes: string | null;
};

export type ReminderInput = {
	title?: string;
	due?: Date | number;
	/** due の時刻に知らせる。 */
	alarm?: boolean;
	notes?: string;
	/** 0 (なし) から 9。1 が最も高い。 */
	priority?: number;
	completed?: boolean;
	calendarId?: string;
};

type RawEvent = Omit<CalendarEvent, "start" | "end"> & { start: number; end: number };
type RawReminder = Omit<Reminder, "due" | "completedAt"> & { due: number | null; completedAt: number | null };

/** 日時をミリ秒にした引数を作る。 */
function times<T extends Record<string, unknown>>(input: T, keys: string[]): Record<string, unknown> {
	const result: Record<string, unknown> = { ...input };

	for (const key of keys) {
		if (key in input) {
			result[key] = toMillis(input[key] as Date | number | undefined);
		}
	}

	return result;
}

function toEvent(raw: RawEvent): CalendarEvent {
	return { ...raw, start: new Date(raw.start), end: new Date(raw.end) };
}

function toReminder(raw: RawReminder): Reminder {
	return { ...raw, due: fromMillis(raw.due), completedAt: fromMillis(raw.completedAt) };
}

export const Calendar = {
	isAvailable: (): boolean => nativeAvailable("calendar"),
	status: (entity: CalendarEntity = "event"): DeviceTask<CalendarPermission> =>
		callNative("calendar", "status", { entity }),
	/** 許可画面を出す。writeOnly は予定の追加だけを求める。 */
	requestAccess: (entity: CalendarEntity = "event", options: { writeOnly?: boolean } = {}): DeviceTask<boolean> =>
		callNative("calendar", "requestAccess", { entity, ...options }),
	calendars: (entity: CalendarEntity = "event"): DeviceTask<CalendarInfo[]> =>
		callNative("calendar", "calendars", { entity }),
	/** 期間内の予定。期間は 4 年まで。 */
	events: (start: Date | number, end: Date | number, calendarIds?: string[]): DeviceTask<CalendarEvent[]> =>
		mapTask(callNative<RawEvent[]>("calendar", "events", {
			start: toMillis(start), end: toMillis(end), calendarIds,
		}), (list) => list.map(toEvent)),
	createEvent: (input: EventInput): DeviceTask<{ id: string }> => {
		if (!input.title || input.start === undefined || input.end === undefined) {
			return task(() => { throw new DeviceError("invalid"); });
		}

		return callNative("calendar", "createEvent", times(input, ["start", "end"]));
	},
	updateEvent: (id: string, input: EventInput): DeviceTask<{ id: string }> =>
		callNative("calendar", "updateEvent", { ...times(input, ["start", "end"]), id }),
	/** future が true なら、繰り返しの以降もすべて消す。 */
	removeEvent: (id: string, options: { future?: boolean } = {}): DeviceTask<boolean> =>
		callNative("calendar", "removeEvent", { id, ...options }),
	/** completed を省くとすべて。 */
	reminders: (options: { completed?: boolean; calendarIds?: string[] } = {}): DeviceTask<Reminder[]> =>
		mapTask(callNative<RawReminder[]>("calendar", "reminders", { ...options, entity: "reminder" }),
			(list) => list.map(toReminder)),
	createReminder: (input: ReminderInput): DeviceTask<{ id: string }> =>
		callNative("calendar", "createReminder", { ...times(input, ["due"]), entity: "reminder" }),
	updateReminder: (id: string, input: ReminderInput): DeviceTask<{ id: string }> =>
		callNative("calendar", "updateReminder", { ...times(input, ["due"]), id, entity: "reminder" }),
	removeReminder: (id: string): DeviceTask<boolean> =>
		callNative("calendar", "removeReminder", { id, entity: "reminder" }),
};
