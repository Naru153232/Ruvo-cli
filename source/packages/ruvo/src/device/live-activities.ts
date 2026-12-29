// ライブアクティビティ: ロック画面と Dynamic Island に出す、続いている出来事の表示 (iOS 16.2 以降)。
import { callNative, mapTask, nativeAvailable, onHeldEvent, toMillis } from "ruvo/native";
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
};

export type ActivityState = "active" | "ended" | "dismissed" | "stale" | "unknown";
export type ActivityInfo = { id: string; name: string; state: ActivityState; content: ActivityContent };

/** 内容の日時をミリ秒にする。 */
function encode(content: ActivityContent): Record<string, unknown> {
	return { ...content, endsAt: toMillis(content.endsAt) };
}

export const LiveActivities = {
	/** 対応端末で、利用者が設定で許しているか。 */
	isAvailable: (): boolean => nativeAvailable("liveActivities"),
	enabled: (): DeviceTask<boolean> => callNative("liveActivities", "available"),
	/**
	 * 始めて識別子を返す。push が true なら、サーバーから更新するためのトークンが
	 * onPushToken に届く。name は種類の名前で、後から変えられない。
	 */
	start: (
		name: string,
		content: ActivityContent,
		options: { staleDate?: Date | number; relevance?: number; push?: boolean } = {},
	): DeviceTask<string> => mapTask(callNative<{ id: string }>("liveActivities", "start", {
		name, content: encode(content), staleDate: toMillis(options.staleDate),
		relevance: options.relevance, push: options.push,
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
