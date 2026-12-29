// ブラウザで動く ruvo/system。標準の API があるものだけを使い、ないものは unavailable にする。
import { webWatch } from "ruvo/events-web";
import { DeviceError, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { prompt } from "ruvo/prompt";
import type { Battery, Connectivity, DeviceInfo } from "ruvo/system";

/** openURL が受け付ける種類。ネイティブのホストと同じにする。 */
const SCHEMES = /^(?:https|http|mailto|tel|sms|facetime|maps|itms-apps):[!-~]+$/i;

type Sentinel = { release(): Promise<void>; released?: boolean };

// ネイティブアプリの型検査にも使うため、ここで必要なブラウザの型だけを書く。
type Browser = {
	open?(url: string, target: string, features: string): unknown;
	navigator?: {
		userAgent?: string;
		userAgentData?: { platform?: string; mobile?: boolean };
		language?: string;
		languages?: readonly string[];
		onLine?: boolean;
		getBattery?: () => Promise<unknown>;
		wakeLock?: { request(type: "screen"): Promise<Sentinel> };
	};
	document?: {
		visibilityState?: string;
		addEventListener(type: string, listener: () => void): void;
		removeEventListener(type: string, listener: () => void): void;
	};
};

const web = globalThis as unknown as Browser;

/** OS にあたる機能がないときの結果。 */
function unavailable<T>(): DeviceTask<T> {
	return task<T>((_, fail) => fail(new DeviceError("unavailable")));
}

/** 値をすぐに返す。 */
function done<T>(value: () => T): DeviceTask<T> {
	return task<T>((finish) => finish(value()));
}

/** ブラウザが知らせる名前から、OS の名前を読む。分からなければ空。 */
function systemName(agent: string): string {
	const hinted = web.navigator?.userAgentData?.platform;

	if (hinted) {
		return hinted;
	}

	if (/iPhone|iPad|iPod/.test(agent)) {
		return "iOS";
	}

	if (/Android/.test(agent)) {
		return "Android";
	}

	if (/Mac OS X/.test(agent)) {
		return "macOS";
	}

	if (/Windows/.test(agent)) {
		return "Windows";
	}

	return /Linux/.test(agent) ? "Linux" : "";
}

/** 機種と OS の版は、ブラウザからは分からないので空にする。 */
function device(): DeviceInfo {
	const agent = web.navigator?.userAgent ?? "";
	const locale = web.navigator?.language ?? "";
	let idiom: DeviceInfo["idiom"] = "unknown";

	if (/iPad/.test(agent) || (/Android/.test(agent) && !/Mobile/.test(agent))) {
		idiom = "pad";
	} else if (/iPhone|iPod|Android/.test(agent)) {
		idiom = "phone";
	}

	return {
		model: "",
		modelIdentifier: "",
		systemName: systemName(agent),
		systemVersion: "",
		idiom,
		locale,
		languages: [...(web.navigator?.languages ?? (locale ? [locale] : []))],
		timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
		isSimulator: false,
	};
}

/** 一度だけ値を読み、読み取りをやめる。 */
function once<T>(topic: "battery" | "connectivity"): DeviceTask<T> {
	return task<T>((finish, fail) => {
		let stop: (() => void) | undefined;
		let received = false;

		stop = webWatch(topic, (value) => {
			received = true;
			finish(value as T);
			stop?.();
		}, () => fail(new DeviceError("unavailable")));

		// connectivity は、戻り値が決まる前に値が届く。
		if (received) {
			stop();
		}

		return stop;
	});
}

/** 変化を受け取り始め、戻り値で止める。非対応のブラウザでは何も届かない。 */
function watch<T>(topic: "battery" | "connectivity", listener: (value: T) => void): () => void {
	return webWatch(topic, (value) => listener(value as T), () => undefined);
}

/** 押下の中で、新しいタブかほかのアプリに渡す。 */
function openURL(url: string): DeviceTask<void> {
	return prompt<void>(() => {
		if (typeof url !== "string" || !SCHEMES.test(url)) {
			throw new DeviceError("invalid");
		}

		if (typeof web.open !== "function") {
			throw new DeviceError("unavailable");
		}
	}, (finish) => {
		web.open!(url, "_blank", "noopener,noreferrer");
		finish();
	});
}

/** 画面を消さない指定と、今持っているロック。 */
let wanted = false;
let lock: Sentinel | undefined;

/** ロックを取る。タブが隠れると OS が外すので、戻ったときにも呼ぶ。 */
async function acquire(): Promise<void> {
	if (!wanted || web.document?.visibilityState === "hidden" || (lock && !lock.released)) {
		return;
	}

	const found = await web.navigator!.wakeLock!.request("screen");

	// 待っている間にやめた場合と、重ねて取った場合は、すぐに返す。
	if (!wanted || (lock && !lock.released)) {
		await found.release();
		return;
	}

	lock = found;
}

/** 戻ってきたときの取り直し。失敗しても次の機会がある。 */
function reacquire(): void {
	void acquire().catch(() => undefined);
}

/** Wake Lock で画面を消さない。 */
function setIdleTimerDisabled(disabled: boolean): DeviceTask<void> {
	if (!web.navigator?.wakeLock) {
		return unavailable();
	}

	return task<void>((finish, fail) => {
		wanted = disabled === true;

		if (!wanted) {
			web.document?.removeEventListener("visibilitychange", reacquire);
			const current = lock;

			lock = undefined;
			void (current?.release() ?? Promise.resolve()).then(() => finish(), () => finish());
			return;
		}

		web.document?.addEventListener("visibilitychange", reacquire);
		acquire().then(() => finish(), () => fail(new DeviceError("denied")));
	});
}

export const webSystem = {
	device: (): DeviceTask<DeviceInfo> => done(device),
	battery: (): DeviceTask<Battery> => once("battery"),
	connectivity: (): DeviceTask<Connectivity> => once("connectivity"),
	watch,
	openURL,
	setIdleTimerDisabled,
	unavailable,
};
