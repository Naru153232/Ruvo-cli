// App Store の評価を頼む (iOS)。表示するかどうかと回数は OS が決める。
import { nativeAvailable, promptNative } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

export const AppReview = {
	isAvailable: (): boolean => nativeAvailable("review"),
	/** 押下の中で呼ぶ。画面が出たかどうかは分からない。 */
	request: (): DeviceTask<void> => promptNative("review", "request"),
};
