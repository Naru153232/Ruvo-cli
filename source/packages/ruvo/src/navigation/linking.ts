// ruvo/linking。URL を OS の標準のアプリ(ブラウザ、メール、電話など)で開く。
import { DeviceError, byteLength, host, submit, task, takeGesture } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { runtime } from "ruvo/runtime";

const ADDRESS = /^(?:https?:\/\/|mailto:|tel:|sms:)[!-~]+$/;

type Browser = { open?(url: string, target: string, features: string): unknown };

/** 環境が URL を開けるか。 */
function available(): boolean {
	const info = host()?.hostInfo;

	if (info?.name === "web") {
		return typeof (globalThis as unknown as Browser).open === "function";
	}

	return info?.openUrl === true;
}

export const Linking = {
	isAvailable: available,
	/**
	 * `https`、`http`、`mailto`、`tel`、`sms` の URL を開く。押下一回につき一度だけ呼べる。
	 * 空白や日本語は、先に `encodeURI` で符号化する。
	 */
	openURL(url: string): DeviceTask<void> {
		const gesture = runtime.gesture;

		return task<void>((finish, fail) => {
			if (typeof url !== "string" || !ADDRESS.test(url)) {
				throw new DeviceError("invalid");
			}

			if (byteLength(url, 8192) > 8192) {
				throw new DeviceError("too_large");
			}

			const engine = host();

			if (!engine || !available()) {
				throw new DeviceError("unavailable");
			}

			takeGesture(gesture, "prompt");

			if (engine.hostInfo?.name === "web") {
				(globalThis as unknown as Browser).open!(url, "_blank", "noopener,noreferrer");
				finish();
				return;
			}

			return submit(engine, "device", ["open", url], { finish: () => finish(), fail });
		});
	},
};
