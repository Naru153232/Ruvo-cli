// ライブアクティビティ: ロック画面と Dynamic Island に出す、続いている出来事の表示 (iOS 16.2 以降)。
import { callNative, mapTask, nativeAvailable, onHeldEvent, onStoredEvent, toMillis } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

/** 表示する内容。全体で 4 KB まで。 */
export type ActivityContent = {
	title: string;
	subtitle?: string;
	/** 右側と Dynamic Island に出す短い値。 */
	value?: string;
	/** 0 から 1 の進み具合。 */
	progress?: number;
	/** この時刻までの残り時間を OS が数えて表示する。 */
	endsAt?: Date | number;
	/** SF Symbols の名前。例: "bicycle"。 */
	symbol?: string;
	/** #rrggbb。 */
	tint?: string;
	/** ボタン。4 個まで。押せるのは iOS 17 以降で、それより前は表示しない。 */
	actions?: LiveActivityButton[];
	/** `staleDate` を過ぎたら、`title` の代わりに出す文字。 */
	staleTitle?: string;
	/** `staleDate` を過ぎたら、`subtitle` の代わりに出す文字。 */
	staleSubtitle?: string;
};

export type LiveActivityButton = {
	id: string;
	label: string;
	/** SF Symbols の名前。 */
	symbol?: string;
	/** #rrggbb。省くと内容の `tint`。 */
	tint?: string;
	/** 選ばれた形で表示する。押すと、そのボタンだけが選ばれ、もう一度押すと解除する。 */
	selected?: boolean;
};

/** ボタンを押した出来事。 */
export type LiveActivityPress = {
	/** `completeAction` に渡す識別子。 */
	eventId: string;
	activityId: string;
	name: string;
	actionId: string;
	/** 押した後に選ばれているか。 */
	selected: boolean;
	/** 押した日時 (ミリ秒)。 */
	at: number;
};

export type ActivityState = "active" | "ended" | "dismissed" | "stale" | "pending" | "unknown";
export type ActivityInfo = { id: string; name: string; state: ActivityState; content: ActivityContent };

/** 内容の日時をミリ秒にする。 */
function encode(content: ActivityContent): Record<string, unknown> {
	return { ...content, endsAt: toMillis(content.endsAt) };
}

export const LiveActivities = {
	/** 対応端末で、利用者が設定で許しているか。 */
	isAvailable: (): boolean => nativeAvailable("liveActivities"),
	enabled: (): DeviceTask<boolean> => callNative("liveActivities", "available"),
	/** 開始時刻を予約できるか (iOS 26 以降で、利用者が許している)。 */
	canSchedule: (): DeviceTask<boolean> => callNative("liveActivities", "canSchedule"),
	/**
	 * `startsAt` を付けると、その時刻に OS が始める (iOS 26 以降、`alert` が必須)。
	 * 同時に出せる数の上限に達したら `busy` で失敗する。
	 * 始めて識別子を返す。push が true なら、サーバーから更新するためのトークンが
	 * onPushToken に届く。name は種類の名前で、後から変えられない。
	 */
	start: (
		name: string,
		content: ActivityContent,
		options: {
			staleDate?: Date | number;
			relevance?: number;
			push?: boolean;
			startsAt?: Date | number;
			alert?: { title: string; body?: string };
		} = {},
	): DeviceTask<string> => mapTask(callNative<{ id: string }>("liveActivities", "start", {
		name, content: encode(content), staleDate: toMillis(options.staleDate),
		relevance: options.relevance, push: options.push,
		startsAt: toMillis(options.startsAt), alert: options.alert,
	}), (result) => result.id),
	/** 表示を変える。alert を付けると、端末を鳴らして知らせる。 */
	update: (
		id: string,
		content: ActivityContent,
		options: { staleDate?: Date | number; relevance?: number; alert?: { title: string; body?: string } } = {},
	): DeviceTask<void> => callNative("liveActivities", "update", {
		id, content: encode(content), staleDate: toMillis(options.staleDate),
		relevance: options.relevance, alert: options.alert,
	}),
	/** 終える。dismissal を省くと OS の既定 (最大 4 時間ロック画面に残る)。 */
	end: (
		id: string,
		options: { content?: ActivityContent; dismissal?: "default" | "immediate"; dismissAt?: Date | number } = {},
	): DeviceTask<boolean> => callNative("liveActivities", "end", {
		id, content: options.content ? encode(options.content) : null,
		dismissal: options.dismissal, dismissAt: toMillis(options.dismissAt),
	}),
	list: (): DeviceTask<ActivityInfo[]> => callNative("liveActivities", "list"),
	/**
	 * ボタンを押した出来事を、押した順に受け取る。アプリが動いていない間の分も届く。
	 * `completeAction` を呼ぶまで端末に残り、もう一度届くことがある。
	 */
	onAction: (listener: (event: LiveActivityPress) => void): (() => void) =>
		onStoredEvent("liveActivities", "action", listener),
	completeAction: (eventId: string): DeviceTask<boolean> =>
		callNative("liveActivities", "completeAction", { eventId }),
	/** 状態の変化 (利用者が消したなど)。 */
	onStateChange: (listener: (event: { id: string; state: ActivityState }) => void): (() => void) =>
		onHeldEvent("liveActivities", "state", listener),
	/** サーバーから更新するための 16 進のトークン。 */
	onPushToken: (listener: (event: { id: string; token: string }) => void): (() => void) =>
		onHeldEvent("liveActivities", "pushToken", listener),
	/** サーバーから開始するためのトークン (iOS 17.2 以降)。 */
	onPushToStartToken: (listener: (event: { token: string }) => void): (() => void) =>
		onHeldEvent("liveActivities", "pushToStartToken", listener),
};
