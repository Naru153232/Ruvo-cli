// 指紋や顔による本人確認。結果だけを受け取り、生体の情報には触れない。
import { DeviceError, host, submit } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { checkReason } from "ruvo/biometric-data";
import type { BiometricService } from "ruvo/biometric-data";
import { prompt } from "ruvo/prompt";

export type { BiometricService } from "ruvo/biometric-data";

/** ホストが起動時に調べた対応状況を返す。Web では使えない。 */
function available(): boolean {
	return host()?.hostInfo?.biometrics === true;
}

/** 押下一回につき一度だけ OS の確認画面を開く。 */
function authenticate(reason: string): DeviceTask<void> {
	return prompt<void>(() => {
		checkReason(reason);

		if (!available()) {
			throw new DeviceError("unavailable");
		}
	}, (finish, fail) => {
		const engine = host();

		if (!engine) {
			throw new DeviceError("unavailable");
		}

		return submit(engine, "service", ["biometrics", reason], { finish: () => finish(), fail });
	});
}

export const Biometrics: BiometricService = { isAvailable: available, authenticate };
