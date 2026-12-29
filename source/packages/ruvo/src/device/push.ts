// リモート通知 (APNs) の端末トークン (iOS)。通知の表示と押下は ruvo/notifications が受け持つ。
import { callNative, mapTask, nativeAvailable, onNativeEvent } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

export const Push = {
	isAvailable: (): boolean => nativeAvailable("push"),
	/**
	 * APNs に登録し、16 進の端末トークンを返す。サーバーに送って通知の宛先にする。
	 * 先に ruvo/notifications の Permissions.request("notifications") で表示の許可を得ておく。
	 */
	register: (): DeviceTask<string> =>
		mapTask(callNative<{ token: string }>("push", "register"), (result) => result.token),
	unregister: (): DeviceTask<void> => callNative("push", "unregister"),
	isRegistered: (): DeviceTask<boolean> => callNative("push", "isRegistered"),
	/** OS がトークンを変えたときにも届く。 */
	onToken: (listener: (token: string) => void): (() => void) =>
		onNativeEvent<{ token: string }>("push", "token", (data) => listener(data.token)),
};
