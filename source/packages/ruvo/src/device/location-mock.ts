// テスト専用の位置情報。許可も座標もブラウザや OS に問い合わせない。
import { DeviceError, task } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
import { approximate } from "ruvo/location-data";
import type { LocationPermission, LocationService, Position } from "ruvo/location-data";

/** 代役には丸め前の測定値か、再現したいエラーの名前を指定する。 */
export function createLocationMock(answer: Position | DeviceErrorCode): LocationService {
	return {
		/** 非対応を指定したときだけ利用を断る。 */
		isAvailable(): boolean {
			return answer !== "unavailable";
		},
		/** 実際の設定に影響しない許可状態を返す。 */
		permission(): DeviceTask<LocationPermission> {
			return task((finish) => {
				if (answer === "unavailable") {
					throw new DeviceError("unavailable");
				}

				finish(answer === "denied" ? "denied" : "granted");
			});
		},
		/** 実際と同じ検証、丸め、中止を適用する。 */
		current(): DeviceTask<Position> {
			return task((finish) => {
				if (typeof answer === "string") {
					throw new DeviceError(answer);
				}

				finish(approximate(answer));
			});
		},
	};
}
