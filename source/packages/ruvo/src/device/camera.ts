// ボタン操作から OS の撮影画面またはブラウザの画像選択を開き、プレビューを一枚返す。
import { DeviceError, host, submit, takeGesture, task, whenSettled } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import type { Engine } from "ruvo/runtime";
import { runtime } from "ruvo/runtime";
import { pick, supportsPicker } from "ruvo/camera-web";

export type Photo = Readonly<{
	/** Image の src 専用。永続化や通信には使わない。 */
	src: string;
	width: number;
	height: number;
	/** 今後の読み込みを止める。表示中の Image はアプリが取り除く。 */
	release(): void;
}>;

export type CameraService = {
	isAvailable(): boolean;
	capture(): DeviceTask<Photo>;
};

let pending: DeviceTask<Photo> | undefined;
let current: Photo | undefined;

/** 撮影や選択を開始せずにホストが提供する機能を調べる。 */
function available(): boolean {
	try {
		const info = host()?.hostInfo;

		return info?.name === "web" ? supportsPicker() : info?.camera === true;
	} catch {
		return false;
	}
}

/** 画素やファイルパスを受け付けず、Engine が発行した名前と寸法だけを使う。 */
function received(engine: Engine, value: string | null): Photo {
	if (!value || value.length > 128) {
		throw new DeviceError("io");
	}

	const photo: unknown = JSON.parse(value);

	if (!photo || typeof photo !== "object" || !("src" in photo)
		|| !("width" in photo) || !("height" in photo)) {
		throw new DeviceError("io");
	}

	const { src, width, height } = photo;

	if (typeof src !== "string" || !/^ruvo-photo:[1-9][0-9]{0,18}$/.test(src)
		|| typeof width !== "number" || !Number.isInteger(width) || width < 1 || width > 640
		|| typeof height !== "number" || !Number.isInteger(height) || height < 1 || height > 640) {
		throw new DeviceError("io");
	}

	return { src, width, height, release: () => engine.commit([["camera", 0, "release", src]]) };
}

/** 成功した一枚と交換し、以前の参照の二重解放や再利用を防ぐ。 */
function keep(photo: Photo): Photo {
	current?.release();
	let live = true;

	/** 終了時にも呼べるように、同じ参照は一度だけ手放す。 */
	function release(): void {
		if (!live) {
			return;
		}

		live = false;

		if (current === result) {
			current = undefined;
		}

		photo.release();
	}
	const result = Object.freeze({ ...photo, release });

	current = result;
	return result;
}

/** 利用者の押下中だけ受け付ける。キャンセルやエラーのときは前の画像を残す。 */
function capture(): DeviceTask<Photo> {
	const gesture = runtime.gesture;

	if (pending) {
		return task<Photo>(() => { throw new DeviceError("busy"); });
	}

	const request = task<Photo>((finish, fail) => {
		const engine = host();

		if (!engine || !available()) {
			throw new DeviceError("unavailable");
		}

		takeGesture(gesture, "prompt");

		if (engine.hostInfo?.name === "web") {
			return pick((photo) => finish(keep(photo)), fail);
		}

		return submit(engine, "camera", ["capture"], {
			/** 返答を検査した後にだけ、前の写真と交換する。 */
			finish(value) {
				try {
					finish(keep(received(engine, value)));
				} catch {
					fail(new DeviceError("io"));
				}
			},
			fail,
		});
	});

	pending = request;
	/** 古い依頼の完了が、新しい依頼の中止処理を消さないようにする。 */
	function done(): void {
		if (pending === request) {
			pending = undefined;
		}
	}
	return whenSettled(request, done);
}

/** 開発時の差し替えで OS の返答やブラウザの URL を残さない。 */
function cleanup(): void {
	pending?.cancel();
	current?.release();
}
host()?.onDispose?.(cleanup);

export const Camera: CameraService = { isAvailable: available, capture };
