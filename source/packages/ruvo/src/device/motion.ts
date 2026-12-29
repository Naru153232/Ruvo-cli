// 加速度、ジャイロ、磁気、姿勢、気圧、歩数 (iOS の CoreMotion)。
import { callNative, fromMillis, mapTask, nativeAvailable, onNativeEvent, toMillis } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

export type Sensor = "accelerometer" | "gyroscope" | "magnetometer" | "deviceMotion" | "altimeter" | "pedometer";
export type Vector = { x: number; y: number; z: number };
export type DeviceMotion = {
	attitude: { roll: number; pitch: number; yaw: number };
	gravity: Vector;
	userAcceleration: Vector;
	rotationRate: Vector;
	/** 北からの角度。磁気が使えなければ null。 */
	heading: number | null;
};
export type Altitude = { relativeAltitude: number; pressure: number };
export type Pedometer = {
	start: Date;
	end: Date;
	steps: number;
	distance: number | null;
	floorsAscended: number | null;
	floorsDescended: number | null;
};

/** センサーごとの値の型。 */
export type SensorValue = {
	accelerometer: Vector;
	gyroscope: Vector;
	magnetometer: Vector;
	deviceMotion: DeviceMotion;
	altimeter: Altitude;
	pedometer: Pedometer;
};

type RawPedometer = Omit<Pedometer, "start" | "end"> & { start: number; end: number };

/** 歩数の時刻を日時にする。 */
function toPedometer(raw: RawPedometer): Pedometer {
	return { ...raw, start: fromMillis(raw.start)!, end: fromMillis(raw.end)! };
}

/**
 * センサーの値を受け取り始める。interval はミリ秒 (10 から 1000、既定 100)。
 * 戻り値の関数で止める。使えなければ onError に code が届く。
 */
function watch<S extends Sensor>(
	sensor: S,
	listener: (value: SensorValue[S]) => void,
	options: { interval?: number; from?: Date; onError?: (code: string) => void } = {},
): () => void {
	const unsubscribe = onNativeEvent<unknown>("motion", sensor, (data) => {
		listener((sensor === "pedometer" ? toPedometer(data as RawPedometer) : data) as SensorValue[S]);
	});
	const unsubscribeError = onNativeEvent<{ sensor: string; code: string }>("motion", "error", (data) => {
		if (data.sensor === sensor) {
			options.onError?.(data.code);
		}
	});
	const started = callNative("motion", "start", {
		sensor, interval: options.interval, from: toMillis(options.from),
	});

	started.catch((error: { code?: string }) => options.onError?.(error?.code ?? "io"));

	return () => {
		unsubscribe();
		unsubscribeError();
		void callNative("motion", "stop", { sensor }).catch(() => undefined);
	};
}

export const Motion = {
	isAvailable: (): boolean => nativeAvailable("motion"),
	/** センサーごとに、この端末にあるか。 */
	availability: (): DeviceTask<Record<Sensor, boolean>> => callNative("motion", "availability"),
	watch,
	stopAll: (): DeviceTask<void> => callNative("motion", "stopAll"),
	/** 過去の歩数。OS は 7 日前までを保持する。 */
	pedometer: (start: Date | number, end: Date | number): DeviceTask<Pedometer> =>
		mapTask(callNative<RawPedometer>("motion", "pedometerQuery", {
			start: toMillis(start), end: toMillis(end),
		}), toPedometer),
};
