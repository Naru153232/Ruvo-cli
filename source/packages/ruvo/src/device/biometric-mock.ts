// テスト用の本人確認。OS の画面を開かず、指定した結果を返す。
import { DeviceError, task } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
import { checkReason } from "ruvo/biometric-data";
import type { BiometricService } from "ruvo/biometric-data";

/** 成功か、再現したいエラーの名前を渡す。 */
export function createBiometricMock(answer: "success" | DeviceErrorCode): BiometricService {
	return {
		/** 非対応を指定したときだけ利用を断る。 */
		isAvailable(): boolean {
			return answer !== "unavailable";
		},
		/** 理由の検査と、完了前の中止は実際と同じ。 */
		authenticate(reason: string): DeviceTask<void> {
			return task<void>((finish) => {
				checkReason(reason);

				if (answer !== "success") {
					throw new DeviceError(answer);
				}

				finish();
			});
		},
	};
}
