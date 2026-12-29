// 位置情報の境界で値を検査し、アプリに渡すおおよその位置だけを残す。
import { DeviceError } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

export type LocationPermission = "granted" | "denied" | "prompt" | "unknown";

export type Position = Readonly<{
	/** 北を正とする緯度と東を正とする経度。いずれも 0.01 度単位。 */
	latitude: number;
	longitude: number;
	/** ホストの水平精度に丸めの余裕を加えたメートル数。 */
	accuracy: number;
	/** 取得時刻。1970 年 1 月 1 日 UTC からのミリ秒数。 */
	timestamp: number;
}>;

export interface LocationService {
	/** 許可を要求せずに環境の対応状況だけを調べる。 */
	isAvailable(): boolean;
	/** 位置を取得せず許可状態を照会する。照会できない場合は unknown。 */
	permission(): DeviceTask<LocationPermission>;
	/** 一回の操作につき一つの位置を求める。 */
	current(): DeviceTask<Position>;
}

/** ホストが返した許可の名前を確認する。 */
export function permissionState(value: unknown): LocationPermission {
	if (value === "granted" || value === "denied" || value === "prompt" || value === "unknown") {
		return value;
	}

	throw new DeviceError("io");
}

/** 座標の文字列や無限大を数値へ変換せずに拒否する。 */
function within(value: unknown, limit: number): value is number {
	return typeof value === "number" && Number.isFinite(value) && Math.abs(value) <= limit;
}

/** 検証した四項目だけを返す。高度、速度、端末固有の値はコピーしない。 */
export function approximate(value: unknown): Position {
	if (!value || typeof value !== "object" || Array.isArray(value)) {
		throw new DeviceError("invalid");
	}

	const { latitude, longitude, accuracy, timestamp } = value as Record<string, unknown>;

	if (!within(latitude, 90) || !within(longitude, 180)
		|| !within(accuracy, 41_000_000) || accuracy < 0
		|| !within(timestamp, 8.64e15) || timestamp < 0 || !Number.isSafeInteger(timestamp)) {
		throw new DeviceError("invalid");
	}

	// 緯度と経度をそれぞれ最大 0.005 度丸めるずれを、約 800 m として見込む。
	return Object.freeze({
		latitude: Math.round(latitude * 100) / 100 || 0,
		longitude: Math.round(longitude * 100) / 100 || 0,
		accuracy: Math.ceil(accuracy) + 800,
		timestamp,
	});
}
