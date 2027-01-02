// 端末とアプリのイベントを、一つの形で受け取る (Device.on と、そのフック)。
import { getViewport, onAppEvent } from "ruvo/app";
import { webPermission, webSupports, webWatch } from "ruvo/events-web";
import { AppState, Platform } from "ruvo/environment";
import type { AppStatus, SystemColorScheme } from "ruvo/environment";
import { Motion } from "ruvo/motion";
import type { Altitude, DeviceMotion, Pedometer, Sensor, Vector } from "ruvo/motion";
import { callNative, nativeAvailable, onNativeEvent } from "ruvo/native";
import { host } from "ruvo/operation";
import type { Fold, Insets } from "ruvo/runtime";
import { useEffect, useRef, useState } from "ruvo/state";
import { watchNativeConnectivity } from "ruvo/system";
import type { Battery, Connectivity, PowerState } from "ruvo/system";

/** イベントの名前と、届く値。 */
export type DeviceEvents = {
	orientation: "portrait" | "landscape";
	resize: { width: number; height: number; scale: number };
	safeArea: Insets;
	fold: Fold | null;
	colorScheme: SystemColorScheme;
	textSize: number;
	reducedMotion: boolean;
	highContrast: boolean;
	/** ソフトウェアキーボードが覆う高さ。 */
	keyboard: number;
	appState: AppStatus;
	memoryWarning: null;
	keydown: any;
	keyup: any;
	/** 端末の傾き (ラジアン)。 */
	tilt: DeviceMotion["attitude"];
	motion: DeviceMotion;
	accelerometer: Vector;
	gyroscope: Vector;
	magnetometer: Vector;
	/** 北からの角度 (度)。 */
	heading: number;
	barometer: Altitude;
	steps: Pedometer;
	/** 端末が振られた。 */
	shake: null;
	battery: Battery;
	power: PowerState;
	connectivity: Connectivity;
	/** 画面の明るさ (0 から 1)。 */
	brightness: number;
	headphones: { connected: boolean };
	screenshot: null;
	/** 再生の音量 (0 から 1)。 */
	volume: number;
	proximity: { near: boolean };
	/** 周りの明るさ (ルクス)。 */
	light: number;
};
export type DeviceEventName = keyof DeviceEvents;
export type DeviceEventOptions = {
	/** センサーの間隔 (ミリ秒、10 から 1000)。 */
	interval?: number;
	/** 始められなかったときの理由 ("unavailable"、"denied" など)。 */
	onError?: (code: string) => void;
};

/** viewport から作るイベント。どの OS でも使える。 */
const VIEWPORT = {
	orientation: () => getViewport().orientation,
	resize: () => {
		const { width, height, scale } = getViewport();

		return { width, height, scale };
	},
	safeArea: () => getViewport().safeArea,
	fold: () => getViewport().fold ?? null,
	colorScheme: () => getViewport().colorScheme ?? "light",
	textSize: () => getViewport().fontScale ?? 1,
	reducedMotion: () => getViewport().reducedMotion,
	highContrast: () => getViewport().highContrast ?? false,
	keyboard: () => getViewport().keyboardHeight,
};

/** ネイティブの "system" の機能が届ける名前と、知らせる OS。 */
const SYSTEM: Partial<Record<DeviceEventName, readonly string[]>> = {
	battery: ["ios", "android", "macos", "windows", "linux"],
	power: ["ios", "android", "macos", "windows", "linux"],
	connectivity: ["ios", "android", "macos", "windows", "linux"],
	brightness: ["ios", "android"],
	headphones: ["ios", "android"],
	screenshot: ["ios", "android"],
	volume: ["ios", "android"],
	proximity: ["ios", "android"],
	light: ["android"],
};

/** イベントの名前と、元になるセンサー。 */
const SENSORS: Partial<Record<DeviceEventName, Sensor>> = {
	tilt: "deviceMotion",
	motion: "deviceMotion",
	heading: "deviceMotion",
	accelerometer: "accelerometer",
	gyroscope: "gyroscope",
	magnetometer: "magnetometer",
	barometer: "altimeter",
	steps: "pedometer",
	shake: "accelerometer",
};

/** 一つの取得元を、受け手で分け合う。最後の受け手がいなくなれば止める。 */
type Source = {
	listeners: Set<{ data: (value: any) => void; error?: (code: string) => void }>;
	interval: number;
	stop: () => void;
	/** 状態を表すイベントの最後の値。後から加わった受け手にも渡す。 */
	last?: unknown;
};

/** 出来事ではなく今の状態を表す名前。 */
const STATEFUL = ["battery", "power", "connectivity", "brightness", "headphones", "volume", "proximity", "light"];
const sources = new Map<string, Source>();
let disposing = false;

/** 取得元を始める。 */
function start(key: string, source: Source): () => void {
	const data = (value: unknown) => {
		if (STATEFUL.includes(key)) {
			source.last = value;
		}

		source.listeners.forEach((listener) => listener.data(value));
	};
	const fail = (code: string) => source.listeners.forEach((listener) => listener.error?.(code));

	if (Platform.name === "web") {
		return webWatch(key as DeviceEventName, data, fail);
	}

	const sensor = SENSORS[key as DeviceEventName];

	if (sensor) {
		if (!Motion.isAvailable()) {
			fail("unavailable");
			return () => undefined;
		}

		return Motion.watch(sensor, data as never, { interval: source.interval, onError: fail });
	}

	if (!nativeAvailable("system")) {
		fail("unavailable");
		return () => undefined;
	}

	if (key === "connectivity") {
		return watchNativeConnectivity(data, fail);
	}

	const unsubscribe = onNativeEvent("system", key, data);

	void callNative("system", "watch", { topic: key }).catch((error) => fail(error?.code ?? "io"));
	return () => {
		unsubscribe();
		void callNative("system", "unwatch", { topic: key }).catch(() => undefined);
	};
}

/** 取得元に受け手を足し、戻り値で外す。 */
function share(
	key: string, data: (value: any) => void, options: DeviceEventOptions,
): () => void {
	const interval = options.interval ?? 100;
	let source = sources.get(key);
	const listener = { data, error: options.onError };

	if (!disposing) {
		disposing = true;
		host()?.onDispose?.(() => {
			sources.forEach((active) => active.stop());
			sources.clear();
			disposing = false;
		});
	}

	if (!source) {
		sources.set(key, (source = { listeners: new Set([listener]), interval, stop: () => undefined }));
		source.stop = start(key, source);
	} else {
		source.listeners.add(listener);

		if (source.last !== undefined) {
			listener.data(source.last);
		}

		// より短い間隔を求められたら、始め直す。
		if (SENSORS[key as DeviceEventName] && interval < source.interval) {
			source.interval = interval;
			source.stop();
			source.stop = start(key, source);
		}
	}

	const added = source;

	return () => {
		if (added.listeners.delete(listener) && added.listeners.size === 0 && sources.get(key) === added) {
			sources.delete(key);
			added.stop();
		}
	};
}

/** 加速度の大きさが急に増えたら、振られたとみなす。1 秒は数え直さない。 */
function shake(listener: (value: null) => void, options: DeviceEventOptions): () => void {
	let last = 0;

	// 加速度の取得元は accelerometer の受け手と分け合い、片方の停止で止まらないようにする。
	return share("accelerometer", (value: Vector) => {
		const now = Date.now();

		if (Math.hypot(value.x, value.y, value.z) > 2.5 && now - last > 1000) {
			last = now;
			listener(null);
		}
	}, { ...options, interval: options.interval ?? 50 });
}

/** viewport の値が変わったときだけ知らせる。 */
function viewport(get: () => unknown, listener: (value: any) => void): () => void {
	let previous = JSON.stringify(get());

	return onAppEvent("viewport", () => {
		const value = get();
		const next = JSON.stringify(value);

		if (next !== previous) {
			previous = next;
			listener(value);
		}
	});
}

/** イベントを受け取り始め、戻り値で止める。 */
function on<E extends DeviceEventName>(
	name: E, listener: (value: DeviceEvents[E]) => void, options: DeviceEventOptions = {},
): () => void {
	const emit = listener as (value: any) => void;

	if (name in VIEWPORT) {
		return viewport(VIEWPORT[name as keyof typeof VIEWPORT], emit);
	}

	switch (name) {
		case "appState":
			return AppState.subscribe(emit);
		case "memoryWarning":
			return onAppEvent("memorywarning", () => emit(null));
		case "keydown":
		case "keyup":
			return onAppEvent(name as "keydown" | "keyup", emit);
		case "shake":
			return shake(emit, options);
		case "tilt":
			// Web は向きのイベントから、ネイティブは姿勢センサーから取り出す。
			if (Platform.name !== "web") {
				return share("motion", (value: DeviceMotion) => emit(value.attitude), options);
			}

			return share(name, emit, options);
		case "heading":
			if (Platform.name !== "web") {
				return share("motion", (value: DeviceMotion) => {
					if (value.heading !== null) {
						emit(value.heading);
					}
				}, options);
			}

			return share(name, emit, options);
		default:
			return share(name, emit, options);
	}
}

/** この OS と端末で、そのイベントを受け取れる見込みがあるか。端末にセンサーがなければ onError が届く。 */
function supported(name: DeviceEventName): boolean {
	if (name in VIEWPORT || name === "appState" || name === "memoryWarning"
		|| name === "keydown" || name === "keyup") {
		return true;
	}

	if (Platform.name === "web") {
		return webSupports(name);
	}

	if (SENSORS[name]) {
		return Motion.isAvailable();
	}

	return nativeAvailable("system") && SYSTEM[name]?.includes(Platform.name) === true;
}

export const Device = {
	on,
	supported,
	/** 許可がいる環境 (iOS の Safari) で尋ねる。押下の処理の中で呼ぶ。 */
	requestPermission: (): Promise<boolean> =>
		Platform.name === "web" ? webPermission() : Promise.resolve(true),
};

/** コンポーネントが出ている間だけ、イベントを受け取る。 */
export function useDeviceEvent<E extends DeviceEventName>(
	name: E, listener: (value: DeviceEvents[E]) => void, options: DeviceEventOptions = {},
): void {
	const latest = useRef(listener);

	latest.current = listener;
	useEffect(() => on(name, (value) => latest.current(value), options), [name, options.interval]);
}

/** 最後に届いた値を返す。まだ届いていなければ initial。 */
export function useDeviceValue<E extends DeviceEventName>(
	name: E, initial: DeviceEvents[E], options: DeviceEventOptions = {},
): DeviceEvents[E] {
	const [value, setValue] = useState<DeviceEvents[E]>(() => {
		const read = VIEWPORT[name as keyof typeof VIEWPORT];

		return read ? (read() as DeviceEvents[E]) : initial;
	});

	useDeviceEvent(name, setValue, options);
	return value;
}
