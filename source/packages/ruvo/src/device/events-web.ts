// ブラウザの API から、端末のイベントを受け取る。値の形はネイティブと同じにする。
import type { DeviceEventName } from "ruvo/events";

type Emit = (data: unknown) => void;
type Fail = (code: string) => void;

// ネイティブアプリの型検査にも使うため、ここで必要なブラウザの型だけを書く。
type Target = {
	addEventListener(type: string, listener: (event: any) => void): void;
	removeEventListener(type: string, listener: (event: any) => void): void;
};
type Browser = Partial<Target> & {
	DeviceMotionEvent?: { requestPermission?: () => Promise<string> };
	DeviceOrientationEvent?: { requestPermission?: () => Promise<string> };
	navigator?: {
		onLine?: boolean;
		getBattery?: () => Promise<Target & { level: number; charging: boolean }>;
		connection?: Partial<Target> & { type?: string; saveData?: boolean };
	};
};
const web = globalThis as unknown as Browser;
const G = 9.80665;
const RADIANS = Math.PI / 180;

/** ブラウザで受け取れる名前か。 */
export function webSupports(name: DeviceEventName): boolean {
	switch (name) {
		case "motion":
		case "tilt":
		case "heading":
			return web.DeviceOrientationEvent !== undefined;
		case "accelerometer":
		case "gyroscope":
		case "shake":
			return web.DeviceMotionEvent !== undefined;
		case "battery":
			return typeof web.navigator?.getBattery === "function";
		case "connectivity":
			return web.navigator?.onLine !== undefined;
		default:
			return false;
	}
}

/**
 * iOS の Safari は、動きと向きの読み取りに許可がいる。押下の処理の中で呼ぶ。
 * 許可の仕組みがないブラウザでは true。
 */
export async function webPermission(): Promise<boolean> {
	const requests = [web.DeviceMotionEvent, web.DeviceOrientationEvent]
		.map((event) => event?.requestPermission?.());
	const results = await Promise.all(requests);

	return results.every((result) => result === undefined || result === "granted");
}

/** window のイベントを一つ受け取り、戻り値で止める。 */
function listen(target: Partial<Target> | undefined, type: string, listener: (event: any) => void): () => void {
	target?.addEventListener?.(type, listener);
	return () => target?.removeEventListener?.(type, listener);
}

/** 三つの値がそろっていれば渡す。センサーのない PC では null が届く。 */
function vector(x: unknown, y: unknown, z: unknown, scale: number, emit: Emit): void {
	if (typeof x === "number" && typeof y === "number" && typeof z === "number") {
		emit({ x: x * scale, y: y * scale, z: z * scale });
	}
}

/** 度で届く向きを、ラジアンの姿勢にする。 */
function attitude(event: any): { roll: number; pitch: number; yaw: number } | null {
	if (typeof event.beta !== "number" || typeof event.gamma !== "number") {
		return null;
	}

	return { roll: event.gamma * RADIANS, pitch: event.beta * RADIANS, yaw: (event.alpha ?? 0) * RADIANS };
}

/** 電池の状態を読み、変化も知らせる。 */
function battery(emit: Emit, fail: Fail): () => void {
	const stops: (() => void)[] = [];
	let stopped = false;

	web.navigator?.getBattery?.().then((manager) => {
		if (stopped) {
			return;
		}

		const send = () => emit({
			level: manager.level,
			state: manager.charging ? (manager.level >= 1 ? "full" : "charging") : "unplugged",
		});

		stops.push(listen(manager, "levelchange", send), listen(manager, "chargingchange", send));
		send();
	}, () => fail("unavailable"));

	return () => {
		stopped = true;
		stops.forEach((stop) => stop());
	};
}

/** 通信の状態を読み、変化も知らせる。 */
function connectivity(emit: Emit): () => void {
	const connection = web.navigator?.connection;
	const send = () => emit({
		connected: web.navigator?.onLine !== false,
		expensive: connection?.type === "cellular",
		constrained: connection?.saveData === true,
		interfaces: connection?.type === "wifi" || connection?.type === "cellular"
			? [connection.type]
			: connection?.type === "ethernet" ? ["wired"] : [],
	});
	const stops = [
		listen(web, "online", send), listen(web, "offline", send), listen(connection, "change", send),
	];

	send();
	return () => stops.forEach((stop) => stop());
}

/** ブラウザでイベントを受け取り始め、戻り値で止める。 */
export function webWatch(name: DeviceEventName, emit: Emit, fail: Fail): () => void {
	if (!webSupports(name)) {
		fail("unavailable");
		return () => undefined;
	}

	switch (name) {
		case "battery":
			return battery(emit, fail);
		case "connectivity":
			return connectivity(emit);
		case "accelerometer":
			return listen(web, "devicemotion", (event) => {
				const value = event.accelerationIncludingGravity;

				vector(value?.x, value?.y, value?.z, 1 / G, emit);
			});
		case "gyroscope":
			return listen(web, "devicemotion", (event) => {
				const rate = event.rotationRate;

				vector(rate?.beta, rate?.gamma, rate?.alpha, RADIANS, emit);
			});
		case "heading": {
			// iOS の Safari は webkitCompassHeading、ほかは絶対方位の alpha を使う。
			const absolute = listen(web, "deviceorientationabsolute", (event) => {
				if (typeof event.alpha === "number") {
					emit((360 - event.alpha) % 360);
				}
			});
			const compass = listen(web, "deviceorientation", (event) => {
				if (typeof event.webkitCompassHeading === "number") {
					emit(event.webkitCompassHeading);
				}
			});

			return () => {
				absolute();
				compass();
			};
		}
		case "tilt":
			return listen(web, "deviceorientation", (event) => {
				const value = attitude(event);

				if (value) {
					emit(value);
				}
			});
		default: {
			// "motion": 重力と回転は、直近の devicemotion の値を合わせる。
			let last: any = null;
			const stops = [
				listen(web, "devicemotion", (event) => {
					last = event;
				}),
				listen(web, "deviceorientation", (event) => {
					const value = attitude(event);
					const all = last?.accelerationIncludingGravity;
					const user = last?.acceleration;
					const rate = last?.rotationRate;

					if (!value) {
						return;
					}

					emit({
						attitude: value,
						gravity: {
							x: ((all?.x ?? 0) - (user?.x ?? 0)) / G,
							y: ((all?.y ?? 0) - (user?.y ?? 0)) / G,
							z: ((all?.z ?? 0) - (user?.z ?? 0)) / G,
						},
						userAcceleration: { x: (user?.x ?? 0) / G, y: (user?.y ?? 0) / G, z: (user?.z ?? 0) / G },
						rotationRate: {
							x: (rate?.beta ?? 0) * RADIANS,
							y: (rate?.gamma ?? 0) * RADIANS,
							z: (rate?.alpha ?? 0) * RADIANS,
						},
						heading: event.webkitCompassHeading ?? null,
					});
				}),
			];

			return () => stops.forEach((stop) => stop());
		}
	}
}
