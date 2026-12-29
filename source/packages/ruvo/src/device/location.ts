// 位置を求める操作を一回に限り、終了、中止、時間切れで待機を解く。
import { onAppEvent } from "ruvo/app";
import { bounded } from "ruvo/deadline";
import { DeviceError, host, submit, takeGesture, task, whenSettled } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { runtime } from "ruvo/runtime";
import { geolocation, locate, query } from "ruvo/location-web";
import { approximate, permissionState } from "ruvo/location-data";
import type { LocationPermission, LocationService, Position } from "ruvo/location-data";

type Start<T> = (finish: Finish<T>, fail: Fail) => void | (() => void);
let pending: DeviceTask<Position> | undefined;
let checking: DeviceTask<LocationPermission> | undefined;

/** ホストが位置取得に対応するかを調べるだけで、測位や許可要求を始めない。 */
function available(): boolean {
	try {
		const info = host()?.hostInfo;

		return info?.name === "web" ? !!geolocation() : info?.location === true;
	} catch {
		return false;
	}
}

/** 対応を確かめてから始める。応答がなければ、時間切れで待機を解く。 */
function limited<T>(limit: number, start: Start<T>): DeviceTask<T> {
	return bounded<T>(limit, (finish, fail) => {
		if (!available()) {
			throw new DeviceError("unavailable");
		}

		return start(finish, fail);
	});
}

/** ホストが返した値を検査し、応答の本文をエラーやログに含めない。 */
function native<T>(
	method: "query" | "current", read: (value: unknown) => T, finish: Finish<T>, fail: Fail,
): () => void {
	const engine = host();

	if (!engine) {
		throw new DeviceError("unavailable");
	}

	return submit(engine, "location", [method], {
		/** 照会は固定の文字列、座標は上限のある JSON として受け取る。 */
		finish(value) {
			try {
				if (!value || value.length > 512) {
					throw new DeviceError("io");
				}

				finish(read(method === "query" ? value : JSON.parse(value)));
			} catch {
				fail(new DeviceError("io"));
			}
		},
		fail,
	});
}

/** 許可照会と位置の取得を分け、照会の連打で未完了の要求を増やさない。 */
function permission(): DeviceTask<LocationPermission> {
	if (checking) {
		return task(() => { throw new DeviceError("busy"); });
	}

	const request = limited<LocationPermission>(5_000, (finish, fail) => {
		if (host()?.hostInfo?.name === "web") {
			return query(finish, fail);
		}

		return native("query", permissionState, finish, fail);
	});

	checking = request;
	/** 既に別の照会がある場合は残す。 */
	function done(): void {
		if (checking === request) {
			checking = undefined;
		}
	}
	return whenSettled(request, done);
}

/** 利用者が押した瞬間の操作を一度だけ使う。取得結果は SDK に保存しない。 */
function current(): DeviceTask<Position> {
	if (pending) {
		return task(() => { throw new DeviceError("busy"); });
	}

	const gesture = runtime.gesture;
	const request = limited<Position>(30_000, (finish, fail) => {
		if (runtime.background) {
			throw new DeviceError("denied");
		}

		takeGesture(gesture, "prompt");

		if (host()?.hostInfo?.name === "web") {
			return locate(finish, fail);
		}

		return native("current", approximate, finish, fail);
	});

	pending = request;
	/** 次の押下で新しい位置を求められるようにする。 */
	function done(): void {
		if (pending === request) {
			pending = undefined;
		}
	}
	return whenSettled(request, done);
}

/** 画面の背面移行と開発中のモジュール差し替えで値を受け取らないようにする。 */
function cleanup(): void {
	pending?.cancel();
	checking?.cancel();
}
onAppEvent("pause", cleanup);
host()?.onDispose?.(cleanup);

export const Location: LocationService = { isAvailable: available, permission, current };
