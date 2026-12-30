// ruvo/persisted。JSON にできる値を `Storage` に保存して、次の起動でも使う状態。
import { state } from "ruvo/state";
import { Storage } from "ruvo/storage";
import type { StringStorage } from "ruvo/storage";

export type Persisted<T> = {
	/** 今の値。代入すると保存する。中身だけを変えた場合は保存しない。 */
	value: T;
	/** 保存された値の読み込みが終わった。 */
	readonly ready: boolean;
	/** 直前の読み込みか保存の失敗。秘密の値は `SecureStorage` に保存する。 */
	readonly error: unknown;
};

/** 保存する状態を作る。ファイルの直下で、キーごとに一度だけ呼ぶ。 */
export function persisted<T>(
	key: string,
	initial: T,
	storage: StringStorage = Storage,
): Persisted<T> {
	const current = state<T>(initial);
	const ready = state(false);
	const failure = state<unknown>(undefined);
	/** 読み込みの前に代入された値は、保存された値で上書きしない。 */
	let written = false;
	/** 保存は順番に行い、古い値が後から残らないようにする。 */
	let queue: Promise<void> = Promise.resolve();

	/** 保存先を読む。壊れた値や保存先がない場合は、最初の値を使う。 */
	async function load(): Promise<void> {
		try {
			const text = await storage.get(key);

			if (text !== null && !written) {
				current.value = JSON.parse(text) as T;
			}
		} catch (error) {
			failure.value = error;
		}

		ready.value = true;
	}

	void load();

	return {
		get value() {
			return current.value;
		},
		set value(next) {
			written = true;
			// 値の変更を受けた effect が再び代入する前に、今回の保存順を確定する。
			queue = queue.then(async () => {
				try {
					await storage.set(key, JSON.stringify(next));
					failure.value = undefined;
				} catch (error) {
					failure.value = error;
				}
			});
			current.value = next;
		},
		get ready() {
			return ready.value;
		},
		get error() {
			return failure.value;
		},
	};
}
