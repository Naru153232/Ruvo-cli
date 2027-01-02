// 端末とアプリの状態 : 電池、省電力、温度、通信状態、画面の明るさ、アイコン、設定画面。
// OS ごとに使える呼び出しは docs/use/system.md の表にまとめる。
import { onAppEvent } from "ruvo/app";
import { callNative, nativeAvailable, onNativeEvent, promptNative } from "ruvo/native";
import { DeviceError, host, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { webSystem } from "ruvo/system-web";

export type DeviceInfo = {
	model: string;
	modelIdentifier: string;
	systemName: string;
	systemVersion: string;
	idiom: "phone" | "pad" | "mac" | "tv" | "carPlay" | "unknown";
	locale: string;
	languages: string[];
	timeZone: string;
	isSimulator: boolean;
};
export type AppInfo = { identifier: string; version: string; build: string };
export type Battery = { level: number | null; state: "unknown" | "unplugged" | "charging" | "full" };
export type PowerState = { lowPowerMode: boolean; thermalState: "nominal" | "fair" | "serious" | "critical" | "unknown" };
export type Connectivity = {
	connected: boolean;
	/** 携帯回線やテザリングなど、通信量に料金がかかりうる。 */
	expensive: boolean;
	/** 省データモード。 */
	constrained: boolean;
	interfaces: ("wifi" | "cellular" | "wired")[];
};

/** openURL が受け付ける種類。 */
const URL_SCHEMES = /^(?:https|http|mailto|tel|sms|facetime|maps|itms-apps):/i;

/** 引数の誤りを、どの OS でも同じ失敗にする。 */
function invalid<T>(): DeviceTask<T> {
	return task<T>((_, fail) => fail(new DeviceError("invalid")));
}

/** 種類を確かめてから、OS かブラウザに渡す。 */
function openURL(url: string): DeviceTask<void> {
	if (typeof url !== "string" || !URL_SCHEMES.test(url)) {
		return invalid();
	}

	return onWeb() ? webSystem.openURL(url) : promptNative("system", "openURL", { url });
}

/** ブラウザで動いているか。ネイティブの代わりに system-web.ts を使う。 */
function onWeb(): boolean {
	return host()?.hostInfo?.name === "web";
}

/** ネイティブの手続きを呼ぶ。ブラウザでは、代わりの処理がないものは unavailable になる。 */
function call<T>(method: string, args?: unknown, web?: () => DeviceTask<T>): DeviceTask<T> {
	if (onWeb()) {
		return web ? web() : webSystem.unavailable<T>();
	}

	// Android の DeviceEvents は引数のない手続きでも JSON オブジェクトを読む。
	return callNative<T>("system", method, args ?? {});
}

/** 変化を受け取り始め、戻り値で止める。 */
function watch<T>(topic: "battery" | "power", listener: (value: T) => void): () => void {
	if (onWeb()) {
		// ブラウザは省電力と温度を知らせない。
		return topic === "power" ? () => undefined : webSystem.watch<T>(topic, listener);
	}

	const unsubscribe = onNativeEvent<T>("system", topic, listener);

	void callNative("system", "watch", { topic }).catch(() => undefined);
	return () => {
		unsubscribe();
		void callNative("system", "unwatch", { topic }).catch(() => undefined);
	};
}

type ConnectionListener = { receive: (value: Connectivity) => void; fail?: (code: string) => void };
const connections = new Set<ConnectionListener>();
let lastConnection: Connectivity | undefined;
let stopConnection: (() => void) | undefined;

/** 通信の状態が同じなら、初回通知と復帰時の照会が重なっても一度だけ知らせる。 */
function publishConnection(value: Connectivity): void {
	const last = lastConnection;

	if (last && last.connected === value.connected && last.expensive === value.expensive
		&& last.constrained === value.constrained && last.interfaces.join() === value.interfaces.join()) {
		return;
	}

	lastConnection = value;
	for (const listener of [...connections]) {
		if (connections.has(listener)) {
			listener.receive(value);
		}
	}
}

/** 通知の購読を先に開始する。復帰時に行う照会が遅れても、後から来た通知を優先する。 */
function startConnection(): () => void {
	const topic = "connectivity";
	let probe: DeviceTask<Connectivity> | undefined;
	let active = true;
	const unsubscribe = onNativeEvent<Connectivity>("system", topic, (value) => {
		if (active) {
			probe?.cancel();
			probe = undefined;
			publishConnection(value);
		}
	});
	const resume = onAppEvent("resume", () => {
		if (!active) {
			return;
		}

		probe?.cancel();
		const request = callNative<Connectivity>("system", topic, {});

		probe = request;
		void request.then((value) => {
			if (active && probe === request) {
				probe = undefined;
				publishConnection(value);
			}
		}, () => undefined);
	});

	void callNative("system", "watch", { topic }).catch((error) => {
		if (active) {
			connections.forEach((listener) => listener.fail?.(error?.code ?? "io"));
		}
	});
	return () => {
		active = false;
		probe?.cancel();
		unsubscribe();
		resume();
		void callNative("system", "unwatch", { topic }).catch(() => undefined);
	};
}

/** 全購読を解除したら次回は古い値を使わず、OS の最初の通知を待つ。 */
function stopWatchingConnection(): void {
	stopConnection?.();
	stopConnection = undefined;
	lastConnection = undefined;
	connections.clear();
}

host()?.onDispose?.(stopWatchingConnection);

/** @internal System と Device.on が同じ OS の監視を使う。解除は最後の一人だけが行う。 */
export function watchNativeConnectivity(
	receive: (value: Connectivity) => void, fail?: (code: string) => void,
): () => void {
	const listener = { receive, fail };

	connections.add(listener);
	stopConnection ??= startConnection();
	const initial = lastConnection;

	if (initial) {
		// 登録した側が解除関数を受け取ってから、まだ有効な初期値だけを届ける。
		void Promise.resolve().then(() => {
			if (connections.has(listener) && initial === lastConnection) {
				receive(initial);
			}
		});
	}

	return () => {
		if (connections.delete(listener) && !connections.size) {
			stopWatchingConnection();
		}
	};
}

export type AppIconState = {
	/** この端末とアプリで切り替えられるか。 */
	supported: boolean;
	/** 今の別のアイコンの名前。元のアイコンなら null。 */
	name: string | null;
};

/** 切り替えられない環境では、失敗にせず supported: false を返す。 */
function appIcon(): DeviceTask<AppIconState> {
	const none: AppIconState = { supported: false, name: null };

	if (!nativeAvailable("system")) {
		return task<AppIconState>((finish) => {
			finish(none);
			return () => {};
		});
	}

	// Android の DeviceEvents は、引数がなくても JSON オブジェクトを受け取る。
	const source = callNative<AppIconState>("system", "appIcon", {});
	// macOS などは、この手続きを持たない。
	const result = source.catch((error) => {
		if (error instanceof DeviceError && (error.code === "unavailable" || error.code === "invalid")) {
			return none;
		}

		throw error;
	});

	return Object.assign(result, { cancel: () => source.cancel() });
}

/** alternateIcons の名前だけを渡す。引数の省略や型の誤りを初期化の null と区別する。 */
function setAppIcon(name: string | null): DeviceTask<void> {
	if (name !== null && (typeof name !== "string" || !/^[a-z][a-z0-9_]{0,39}$/.test(name))) {
		return invalid();
	}

	return call("setAppIcon", { name });
}

export const System = {
	isAvailable: (): boolean => onWeb() || nativeAvailable("system"),
	device: (): DeviceTask<DeviceInfo> => call("device", undefined, webSystem.device),
	/** ブラウザにはアプリの識別子と版がないので、Web では unavailable。 */
	app: (): DeviceTask<AppInfo> => call("app"),
	battery: (): DeviceTask<Battery> => call("battery", undefined, webSystem.battery),
	power: (): DeviceTask<PowerState> => call("power"),
	connectivity: (): DeviceTask<Connectivity> => call("connectivity", undefined, webSystem.connectivity),
	onBatteryChange: (listener: (value: Battery) => void): (() => void) => watch("battery", listener),
	onPowerChange: (listener: (value: PowerState) => void): (() => void) => watch("power", listener),
	onConnectivityChange: (listener: (value: Connectivity) => void): (() => void) =>
		onWeb() ? webSystem.watch<Connectivity>("connectivity", listener) : watchNativeConnectivity(listener),
	/** 0 から 1。 */
	brightness: (): DeviceTask<number> => call("brightness"),
	setBrightness: (value: number): DeviceTask<void> =>
		Number.isFinite(value) ? call("setBrightness", { value }) : invalid(),
	/** このアプリの設定画面を開く。アプリごとの画面がない OS では、近い設定画面を開く。 */
	openSettings: (): DeviceTask<void> => call("openSettings"),
	/** https、http、mailto、tel、sms、facetime、maps、itms-apps のリンクを OS で開く。押下の中で呼ぶ。 */
	openURL,
	/** 今のアイコンと、切り替えられるか。iOS と Android 以外は supported が false。 */
	appIcon,
	/** 設定の alternateIcons の名前のアイコンに切り替える。null で元に戻す。 */
	setAppIcon,
	/** 自動ロックを止める。Screen.keepAwake と同じ効果。 */
	setIdleTimerDisabled: (disabled: boolean): DeviceTask<void> =>
		call("setIdleTimer", { disabled }, () => webSystem.setIdleTimerDisabled(disabled)),
};
