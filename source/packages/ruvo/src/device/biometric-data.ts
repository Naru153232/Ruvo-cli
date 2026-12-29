// 本人確認の理由を検査する。代役と実際の画面で同じ規則を使う。
import { DeviceError, byteLength } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

export interface BiometricService {
	/** 生体認証を設定済みの端末か。確認画面は開かない。 */
	isAvailable(): boolean;
	/** 理由を示して本人かを確かめる。成功なら完了し、それ以外は DeviceError になる。 */
	authenticate(reason: string): DeviceTask<void>;
}

/** OS の画面に出す一行の説明だけを受け付ける。 */
export function checkReason(reason: unknown): asserts reason is string {
	if (typeof reason !== "string" || !reason.trim()
		|| /[\u0000-\u001f\u007f-\u009f]/.test(reason)) {
		throw new DeviceError("invalid");
	}

	if (byteLength(reason, 256) > 256) {
		throw new DeviceError("too_large");
	}
}
