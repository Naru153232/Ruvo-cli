// バックグラウンドでの更新と処理 (iOS の BGTaskScheduler、Android の JobScheduler、macOS、Windows、Linux)。
//
// refresh は短い更新 (約 30 秒)、processing は電源や通信を条件にできる長めの処理 (デスクトップは
// 10 分まで)。どの OS でも、アプリが起動している間に始まったときだけ onRun が呼ばれる。iOS では
// 実行する時刻を OS が決める。Android では、画面のないときに始まった分を次に開いたときに届ける。
//デスクトップでは、最小化や別のアプリの後ろでも earliest の後に始まる。
import { callNative, fromMillis, mapTask, nativeAvailable, onNativeEvent, toMillis } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

export type BackgroundKind = "refresh" | "processing";
export type BackgroundRun = { runId: string; kind: BackgroundKind };

export const BackgroundTasks = {
	isAvailable: (): boolean => nativeAvailable("background"),
	/** 次の実行を予約する。同じ種類の予約は置き換わる。 */
	schedule: (
		kind: BackgroundKind,
		options: { earliest?: Date | number; network?: boolean; power?: boolean } = {},
	): DeviceTask<void> => callNative("background", "schedule", {
		kind, earliest: toMillis(options.earliest), network: options.network, power: options.power,
	}),
	cancel: (kind: BackgroundKind): DeviceTask<void> => callNative("background", "cancel", { kind }),
	cancelAll: (): DeviceTask<void> => callNative("background", "cancelAll"),
	pending: (): DeviceTask<{ kind: BackgroundKind; earliest: Date | null }[]> =>
		mapTask(callNative<{ kind: BackgroundKind; earliest: number | null }[]>("background", "pending"),
			(list) => list.map((item) => ({ kind: item.kind, earliest: fromMillis(item.earliest) }))),
	/**
	 * OS が処理を始めたら呼ばれる。終わったら必ず complete を呼ぶ。
	 * 時間切れでは onExpire が呼ばれ、失敗として終わる。
	 */
	onRun: (listener: (run: BackgroundRun) => void): (() => void) =>
		onNativeEvent("background", "run", listener),
	onExpire: (listener: (run: { runId: string }) => void): (() => void) =>
		onNativeEvent("background", "expire", listener),
	complete: (runId: string, success = true): DeviceTask<boolean> =>
		callNative("background", "complete", { runId, success }),
};
