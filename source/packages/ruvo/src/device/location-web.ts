// Web の許可照会と一度だけの測位。実行中は一つの監視番号だけを所有する。
import { DeviceError, deviceError } from "ruvo/operation";
import type { Fail, Finish } from "ruvo/operation";
import { approximate, permissionState } from "ruvo/location-data";
import type { LocationPermission, Position } from "ruvo/location-data";

type Geo = {
	watchPosition(
		success: (result: { coords: Omit<Position, "timestamp">; timestamp: number }) => void,
		error: (error: { code: number }) => void,
		options: { maximumAge: number; enableHighAccuracy: boolean; timeout: number },
	): number;
	clearWatch(id: number): void;
};

type Browser = {
	isSecureContext?: boolean;
	document?: { hidden?: boolean };
	navigator?: {
		userActivation?: { isActive: boolean };
		geolocation?: Geo;
		permissions?: { query(item: { name: string }): Promise<{ state: string }> };
	};
};
const web = globalThis as unknown as Browser;

/** 接続が安全で、開始と停止を両方扱えるときだけ有効にする。 */
export function geolocation(): Geo | undefined {
	const api = web.isSecureContext && web.navigator?.geolocation;

	if (api && typeof api.watchPosition === "function" && typeof api.clearWatch === "function") {
		return api;
	}

	return undefined;
}

/** 許可照会が未実装でも測位を開始して代用しない。 */
export function query(finish: Finish<LocationPermission>, fail: Fail): void {
	const permissions = web.navigator?.permissions;

	if (typeof permissions?.query !== "function") {
		return finish("unknown");
	}

	permissions.query({ name: "geolocation" }).then((result) => {
		try {
			finish(permissionState(result.state));
		} catch {
			fail(new DeviceError("io"));
		}
	}, () => finish("unknown"));
}

/** 成否が決まった時点で監視を外し、中止後に届いた位置を読まない。 */
export function locate(finish: Finish<Position>, fail: Fail): () => void {
	const api = geolocation();

	if (!api) {
		throw new DeviceError("unavailable");
	}

	if (web.document?.hidden || web.navigator?.userActivation?.isActive === false) {
		throw new DeviceError("denied");
	}

	let id: number | undefined;
	let done = false;

	/** 同期的に完了した場合も、番号を受け取ってから解除する。 */
	function stop(): void {
		done = true;

		if (id === undefined) {
			return;
		}

		const previous = id;

		id = undefined;

		try {
			api!.clearWatch(previous);
		} catch {
			// 停止時のブラウザ例外で確定した結果を失わない。以降の通知は破棄する。
		}
	}

	id = api.watchPosition((result) => {
		if (done) {
			return;
		}

		stop();

		try {
			const { latitude, longitude, accuracy } = result.coords;

			finish(approximate({ latitude, longitude, accuracy, timestamp: result.timestamp }));
		} catch {
			fail(new DeviceError("io"));
		}
	}, (error) => {
		if (done) {
			return;
		}

		stop();

		try {
			const code = error.code;

			fail(new DeviceError(code === 1 ? "denied" : code === 2 ? "unavailable"
				: code === 3 ? "timeout" : "io"));
		} catch (error) {
			fail(deviceError(error));
		}
	}, { enableHighAccuracy: false, maximumAge: 0, timeout: 15_000 });

	if (done) {
		stop();
	}

	return stop;
}
