// 鍵やトークンを OS の保管場所に置く。使えない環境で、暗号化しない保存先に切り替えない。
import { DeviceError, host, submit, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { checkSecret } from "ruvo/secret-data";
import type { SecretService } from "ruvo/secret-data";
import type { Request } from "ruvo/storage-data";

export type { SecretService } from "ruvo/secret-data";

/** ホストに OS の保管場所があるかだけを調べる。Web は安全な保管場所がないため常に false。 */
function available(): boolean {
	return host()?.hostInfo?.secrets === true;
}

/** 値を SDK に残さず、検査を通った操作だけをホストに渡す。 */
function execute<T>(op: Request, result: (value: string | null) => T): DeviceTask<T> {
	return task<T>((finish, fail) => {
		checkSecret(op);
		const engine = host();

		if (!engine || !available()) {
			throw new DeviceError("unavailable");
		}

		const args = ["secret", op.method, op.key];

		if (op.method === "set") {
			args.push(op.value);
		}

		return submit(engine, "service", args, { finish: (value) => finish(result(value)), fail });
	});
}

export const SecureStorage: SecretService = {
	isAvailable: available,
	/** 保存していない名前は null。空文字列とは区別する。 */
	get(key: string): DeviceTask<string | null> {
		return execute({ method: "get", key }, (value) => value);
	},
	/** 同じ名前の値があれば差し替える。 */
	set(key: string, value: string): DeviceTask<void> {
		return execute({ method: "set", key, value }, () => undefined);
	},
	/** 保存していない名前でも成功する。 */
	remove(key: string): DeviceTask<void> {
		return execute({ method: "remove", key }, () => undefined);
	},
};
