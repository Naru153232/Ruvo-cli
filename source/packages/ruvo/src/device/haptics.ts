// 押下に反応する短い触覚。機器による強さや波形の選択は OS に委ねる。
import { DeviceError, host, submit, task, takeGesture } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { runtime } from "ruvo/runtime";

export type ImpactStyle = "light" | "medium" | "heavy";
export type NotificationStyle = "success" | "warning" | "error";

/** 対応を確かめ、押下一回につき一度だけホストに依頼する。 */
function play(style: string, allowed: readonly string[]): DeviceTask<void> {
	const gesture = runtime.gesture;

	return task<void>((finish, fail) => {
		if (!allowed.includes(style)) {
			throw new DeviceError("invalid");
		}

		const engine = host();

		if (!engine?.hostInfo?.haptics) {
			throw new DeviceError("unavailable");
		}

		takeGesture(gesture, "impact");
		return submit(engine, "device", ["impact", style], { finish: () => finish(), fail });
	});
}

export const Haptics = {
	/** 端末が短い触覚フィードバックを提供するか。 */
	isAvailable(): boolean {
		return !!host()?.hostInfo?.haptics;
	},
	/** ボタンの押下や長押しに応じて OS に触覚フィードバックを依頼する。 */
	impact(style: ImpactStyle): DeviceTask<void> {
		return play(style, ["light", "medium", "heavy"]);
	},
	/** 選択している項目が変わったことを伝える。 */
	selection(): DeviceTask<void> {
		return play("selection", ["selection"]);
	},
	/** 操作の結果を伝える。 */
	notification(style: NotificationStyle): DeviceTask<void> {
		return play(style, ["success", "warning", "error"]);
	},
};
