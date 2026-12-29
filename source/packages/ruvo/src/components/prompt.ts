// OS の画面を開く操作を、利用者の押下一回につき一度、同時に一件に限る。
import { DeviceError, host, takeGesture, task, whenSettled } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { runtime } from "ruvo/runtime";

type Start<T> = (finish: Finish<T>, fail: Fail) => void | (() => void);
let pending: DeviceTask<unknown> | undefined;

/** 引数と対応状況を先に確かめ、誤りや非対応では押下の枠を使わない。 */
export function prompt<T>(check: () => void, start: Start<T>): DeviceTask<T> {
	const gesture = runtime.gesture;

	if (pending) {
		return task(() => { throw new DeviceError("busy"); });
	}

	const request = task<T>((finish, fail) => {
		check();

		if (runtime.background) {
			throw new DeviceError("denied");
		}

		takeGesture(gesture, "prompt");
		return start(finish, fail);
	});

	pending = request;
	/** 古い依頼の完了が、新しい依頼の枠を空けないようにする。 */
	function done(): void {
		if (pending === request) {
			pending = undefined;
		}
	}
	return whenSettled(request, done);
}

/** 開発中のモジュール差し替えで、古い画面への応答を残さない。 */
function cleanup(): void {
	pending?.cancel();
}
host()?.onDispose?.(cleanup);
