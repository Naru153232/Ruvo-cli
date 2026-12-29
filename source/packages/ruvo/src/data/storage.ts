// ruvo/storage。非機密の文字列をアプリ単位で保存する。永続化できない環境での代替は明示的に選ぶ。
import { DeviceError, host, submit, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { apply, browserStore, validate } from "ruvo/storage-data";
import type { DataStore, Request } from "ruvo/storage-data";

export { DeviceError } from "ruvo/operation";
export type { DeviceErrorCode, DeviceTask } from "ruvo/operation";

export type StringStorage = {
	isAvailable(): boolean;
	get(key: string): DeviceTask<string | null>;
	set(key: string, value: string): DeviceTask<void>;
	remove(key: string): DeviceTask<void>;
};

/** ホストの保存領域に直接アクセスできるのは、Web 版か明示したテスト用ストアのみ。 */
function local(mock?: DataStore): DataStore | undefined {
	if (mock) {
		return mock;
	}

	const engine = host();

	return engine?.hostInfo?.name === "web" ? browserStore(engine.storageScope) : undefined;
}

/** 保存先別の差を閉じ込め、Promise の結果を呼び出し側の型にそろえる。 */
function create(mock?: DataStore): StringStorage {
	/** 端末への依頼は検査を通過した後だけ行う。 */
	function execute<T>(op: Request, result: (value: string | null) => T): DeviceTask<T> {
		return task<T>((finish, fail) => {
			validate(op);
			const store = local(mock);

			if (store) {
				finish(result(apply(store, op)));
				return;
			}

			const engine = host();

			if (!engine?.hostInfo?.storage) {
				throw new DeviceError("unavailable");
			}

			const args = op.method === "set" ? [op.method, op.key, op.value] : [op.method, op.key];

			return submit(engine, "storage", args, { finish: (value) => finish(result(value)), fail });
		});
	}
	return {
		/** ホストに保存先があるか。書き込みの成功や空き容量は保証しない。 */
		isAvailable(): boolean {
			try {
				return !!local(mock) || !!host()?.hostInfo?.storage;
			} catch {
				return false;
			}
		},
		/** 何も保存していないキーは null。空文字列とは区別する。 */
		get(key: string): DeviceTask<string | null> {
			return execute({ method: "get", key }, (value) => value);
		},
		/** 既存の値があれば一件だけ差し替える。 */
		set(key: string, value: string): DeviceTask<void> {
			return execute({ method: "set", key, value }, () => undefined);
		},
		/** 指定したキーが存在する場合だけ消す。 */
		remove(key: string): DeviceTask<void> {
			return execute({ method: "remove", key }, () => undefined);
		},
	};
}

/** 端末やブラウザを使わずに試せる独立したメモリ内ストアを作る。 */
export function createMemoryStorage(): StringStorage {
	let data: string | null = null;

	return create({
		/** このインスタンス内の文字列だけを読む。 */
		read: () => data,
		/** 内容を差し替える。 */
		write: (next) => { data = next; },
	});
}

/** 実際のホストが提供する設定ストア。秘密の保存には使用しない。 */
export const Storage: StringStorage = create();
