// 端末 API が共有するエラーと、実行前や完了待ちに中止できる Promise。
import { message } from "ruvo/messages";
import type { Engine, Runtime } from "ruvo/runtime";

/** DeviceError の理由。文は `ruvo/messages` の `device.理由`。 */
const reasons = [
	"unavailable",
	"denied",
	"invalid",
	"too_large",
	"timeout",
	"busy",
	"cancelled",
	"exists",
	"corrupt",
	"io",
] as const;

export type DeviceErrorCode = (typeof reasons)[number];

/** アプリが code で判定できる失敗。データや保存先をエラー文に埋め込まない。 */
export class DeviceError extends Error {
	readonly code: DeviceErrorCode;

	/** OS に依存しない理由と表示用の説明を設定する。 */
	constructor(code: DeviceErrorCode) {
		const reason = reasons.includes(code) ? code : "io";

		super(message(`device.${reason}`));
		this.name = "DeviceError";
		this.code = reason;
	}
}

/** 通常の await に加えて、結果をまだ受け取っていない間は中止できる。 */
export type DeviceTask<T> = Promise<T> & { cancel(): void };
export type Finish<T> = (value: T) => void;
export type Fail = (error: DeviceError) => void;
type Start<T> = (finish: Finish<T>, fail: Fail) => void | (() => void);

/** ホストが用意した機能を取得する。テスト時や非対応環境では未定義の場合がある。 */
export function host(): Engine | undefined {
	return (globalThis as unknown as { __ruvo?: Engine }).__ruvo;
}

/** ブラウザや OS が通知する失敗を共通のエラーに変換する。 */
export function deviceError(error: unknown): DeviceError {
	if (error instanceof DeviceError) {
		return error;
	}

	const name = error instanceof Error ? error.name : "";

	if (name === "SecurityError" || name === "NotAllowedError") {
		return new DeviceError("denied");
	}

	if (name === "QuotaExceededError") {
		return new DeviceError("too_large");
	}

	if (name === "AbortError") {
		return new DeviceError("cancelled");
	}

	return new DeviceError("io");
}

/** その場での中止は実行前に反映し、完了と中止が重なっても結果を一度だけ返す。 */
export function task<T>(start: Start<T>): DeviceTask<T> {
	let done = false;
	let stop: void | (() => void);
	let rejectTask: Fail;
	const promise = new Promise<T>((resolve, reject) => {
		/** 成功結果を確定する。 */
		function finish(value: T): void {
			if (done) {
				return;
			}

			done = true;
			stop = undefined;
			resolve(value);
		}
		/** 失敗を確定する。 */
		function fail(error: DeviceError): void {
			if (done) {
				return;
			}

			done = true;
			stop = undefined;
			reject(error);
		}
		rejectTask = fail;
		Promise.resolve().then(() => {
			if (done) {
				return;
			}

			try {
				const release = start(finish, fail);

				if (!done) {
					stop = release;
				}
			} catch (error) {
				fail(deviceError(error));
			}
		});
	});

	/** 中止後に届く遅い結果は捨てる。確定済みの更新は巻き戻さない。 */
	function cancel(): void {
		if (done) {
			return;
		}

		const release = stop;

		rejectTask(new DeviceError("cancelled"));
		release?.();
	}
	return Object.assign(promise, { cancel });
}

/** 完了時に加えて中止した時点でも後始末を行い、同じ押下での次の要求を待たせない。 */
export function whenSettled<T>(request: DeviceTask<T>, release: () => void): DeviceTask<T> {
	const stop = request.cancel;

	/** 中止を先に確定し、Promise の通知を待たずに受付枠を空ける。 */
	function cancel(): void {
		stop();
		release();
	}
	void request.then(release, release);
	return Object.assign(request, { cancel });
}

/** TextEncoder がないホストでも、孤立したサロゲートを拒否して UTF-8 の大きさを求める。 */
export function byteLength(text: string, limit: number): number {
	if (text.length > limit) {
		return limit + 1;
	}

	let bytes = 0;

	for (const character of text) {
		const cp = character.codePointAt(0)!;

		if (cp >= 0xd800 && cp <= 0xdfff) {
			throw new DeviceError("invalid");
		}

		bytes += cp <= 0x7f ? 1 : cp <= 0x7ff ? 2 : cp <= 0xffff ? 3 : 4;
	}

	return bytes;
}

type Pending = {
	finish: Finish<string | null>;
	fail: Fail;
	kind: "storage" | "device" | "notification" | "camera" | "location" | "service" | "widget";
};
const pending = new Map<number, Pending>();

/** native ホストが完了した操作だけを解決する。中止後に届いた結果は無視する。 */
function receive(message: { id: number; value: string | null; error?: string }): void {
	const current = pending.get(message.id);

	if (!current) {
		return;
	}

	pending.delete(message.id);

	if (message.error !== undefined) {
		current.fail(new DeviceError(message.error as DeviceErrorCode));
	} else if (message.value === null || typeof message.value === "string") {
		current.finish(message.value);
	} else {
		current.fail(new DeviceError("io"));
	}
}

/** JS エンジン上で単調増加する番号を使い、再読み込み前の結果と区別する。 */
export function submit(
	engine: Engine, kind: Pending["kind"], args: unknown[], outcome: Omit<Pending, "kind">,
): () => void {
	if (pending.size >= 64) {
		throw new DeviceError("busy");
	}

	const id = engine.deviceId = (engine.deviceId ?? 0) + 1;

	engine.deviceResult = receive;
	pending.set(id, { ...outcome, kind });

	try {
		engine.commit([[kind, id, ...args]]);
	} catch (error) {
		pending.delete(id);
		throw error;
	}

	return () => {
		if (pending.delete(id) && kind !== "device") {
			engine.commit([[kind, id, "cancel"]]);
		}
	};
}

/** SDK のモジュールが使われなくなったら、受理済みで未完了の作業を解除する。 */
function cleanup(): void {
	const engine = host();

	if (engine?.deviceResult === receive) {
		engine.deviceResult = undefined;
	}

	for (const [id, item] of pending) {
		pending.delete(id);

		if (item.kind !== "device") {
			engine?.commit([[item.kind, id, "cancel"]]);
		}

		item.fail(new DeviceError("cancelled"));
	}
}
host()?.onDispose?.(cleanup);

/** 同じ押下に対して一度だけ要求を受け付ける。中止した要求は枠を消費しない。 */
export function takeGesture(gesture: Runtime["gesture"], method: "copy" | "impact" | "prompt"): void {
	if (!gesture || gesture[method]) {
		throw new DeviceError("denied");
	}

	gesture[method] = true;
}
