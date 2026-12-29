// 写真ライブラリへの保存と、OS の写真選択画面。Web はブラウザの機能を使う。
import { callNative, nativeAvailable, promptNative } from "ruvo/native";
import { host, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { webPhotosAvailable, webPick, webSave } from "ruvo/photos-web";
import { prompt } from "ruvo/prompt";

export type PhotoPermission = "notDetermined" | "restricted" | "denied" | "authorized" | "limited";
/** addOnly は保存だけの許可。 */
export type PhotoAccess = "readWrite" | "addOnly";

/** 選ばれた画像。JPEG に変換し、長辺を maxDimension 以下に縮めてある。 */
export type PickedPhoto = {
	name: string;
	type: "image/jpeg";
	originalWidth: number;
	originalHeight: number;
	/** base64。 */
	data: string;
};

/** ブラウザで動いている。 */
function onWeb(): boolean {
	return host()?.hostInfo?.name === "web";
}

export const Photos = {
	isAvailable: (): boolean => onWeb() ? webPhotosAvailable() : nativeAvailable("photos"),
	/** 写真の許可がない OS (Android、Windows、Linux、Web) では、いつも authorized。 */
	status: (access: PhotoAccess = "readWrite"): DeviceTask<PhotoPermission> =>
		onWeb() ? task((finish) => finish("authorized")) : callNative("photos", "status", { access }),
	requestAccess: (access: PhotoAccess = "readWrite"): DeviceTask<PhotoPermission> =>
		onWeb() ? task((finish) => finish("authorized")) : callNative("photos", "requestAccess", { access }),
	/** base64 の画像か動画を写真に保存する。保存だけの許可で足りる。Web はダウンロードで、id は null。 */
	save: (data: string, options: { kind?: "image" | "video"; extension?: string } = {}): DeviceTask<{ id: string | null }> =>
		onWeb()
			? task((finish) => finish(webSave(data, options)))
			: callNative("photos", "save", { data, ...options }),
	/**
	 * OS の選択画面で画像を選んでもらう。許可は要らず、選んだものだけが渡る。押下の中で呼ぶ。
	 * limit は 1 から 10 (0 は無制限)。合計はおよそ 2.8 MB まで。
	 */
	pick: (options: { limit?: number; maxDimension?: number; quality?: number } = {}): DeviceTask<PickedPhoto[]> =>
		onWeb()
			? prompt<PickedPhoto[]>(() => {}, (finish, fail) => webPick(options, finish, fail))
			: promptNative("photos", "pick", options),
};
