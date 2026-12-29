// 応答がない操作を打ち切る。完了、失敗、中止のどの場合もタイマーを残さない。
import { DeviceError, deviceError, task } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";

type Timer = {
	setTimeout(callback: () => void, delay: number): number;
	clearTimeout(id: number): void;
};
type Start<T> = (finish: Finish<T>, fail: Fail) => void | (() => void);
const clock = globalThis as unknown as Timer;

/** 許可画面や通信の待ち時間に上限を設け、途中で例外が起きても待機を解く。 */
export function bounded<T>(limit: number, start: Start<T>): DeviceTask<T> {
	return task<T>((finish, fail) => {
		let stop: void | (() => void);
		let done = false;
		const timer = clock.setTimeout(() => {
			if (done) {
				return;
			}

			fail(new DeviceError("timeout"));
			cancel();
		}, limit);

		/** 実行中の待機を中止する。 */
		function cancel(): void {
			done = true;
			clock.clearTimeout(timer);
			stop?.();
		}
		/** 遅い応答は捨てて、現在の処理に対応する制限時間だけを解除する。 */
		function settle<R>(complete: Finish<R>): Finish<R> {
			return (value) => {
				if (done) {
					return;
				}

				done = true;
				clock.clearTimeout(timer);
				complete(value);
			};
		}
		const reject = settle(fail);

		try {
			stop = start(settle(finish), reject);
		} catch (error) {
			reject(deviceError(error));
		}

		return cancel;
	});
}
