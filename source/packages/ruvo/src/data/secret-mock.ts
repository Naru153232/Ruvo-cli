// テスト用の機密情報の保存先。値はメモリだけに置き、OS の保管場所に触れない。
import { DeviceError, task } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
import { checkSecret } from "ruvo/secret-data";
import type { SecretService } from "ruvo/secret-data";
import type { Request } from "ruvo/storage-data";

/** 独立した空の保存先を作る。エラーの名前を渡すと、すべての操作がその理由で失敗する。 */
export function createSecretMock(failure?: DeviceErrorCode): SecretService {
	const values = new Map<string, string>();

	/** 実際と同じ検査と中止を通してから、一件だけ操作する。 */
	function execute<T>(op: Request, apply: () => T): DeviceTask<T> {
		return task<T>((finish) => {
			checkSecret(op);

			if (failure) {
				throw new DeviceError(failure);
			}

			finish(apply());
		});
	}
	return {
		/** 非対応を指定したときだけ利用を断る。 */
		isAvailable(): boolean {
			return failure !== "unavailable";
		},
		/** 保存していない名前は null。 */
		get(key: string): DeviceTask<string | null> {
			return execute({ method: "get", key }, () => values.get(key) ?? null);
		},
		/** 同じ名前の値を差し替える。 */
		set(key: string, value: string): DeviceTask<void> {
			return execute({ method: "set", key, value }, () => { values.set(key, value); });
		},
		/** 保存していない名前でも成功する。 */
		remove(key: string): DeviceTask<void> {
			return execute({ method: "remove", key }, () => { values.delete(key); });
		},
	};
}
