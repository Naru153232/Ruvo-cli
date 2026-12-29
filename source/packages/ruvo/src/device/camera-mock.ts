// テストではアプリに同梱した画像の参照を返し、端末やブラウザに一切触れない。
import { DeviceError, task } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
import type { CameraService, Photo } from "ruvo/camera";

type Fixture = Pick<Photo, "src" | "width" | "height">;

/** 同梱する画像の名前と寸法、または試したい失敗の名前を渡す。 */
export function createCameraMock(answer: Fixture | DeviceErrorCode): CameraService {
	return {
		/** 非対応の指定時だけ false を返す。 */
		isAvailable(): boolean {
			return answer !== "unavailable";
		},
		/** 非同期で返し、完了前に中止できる。実際の許可を求めない。 */
		capture(): DeviceTask<Photo> {
			return task<Photo>((finish) => {
				if (typeof answer === "string") {
					throw new DeviceError(answer);
				}

				const { src, width, height } = answer;

				if (typeof src !== "string" || !/^ruvo-asset:.+/.test(src)
					|| ![width, height].every((v) => Number.isInteger(v) && v > 0 && v <= 640)) {
					throw new DeviceError("invalid");
				}

				finish(Object.freeze({ src, width, height, release: () => {} }));
			});
		},
	};
}
