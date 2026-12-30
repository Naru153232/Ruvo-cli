// ruvo/compat-async-storage。`@react-native-async-storage/async-storage` を Ruvo の Storage で用意する。
// 保存したキーの一覧は持たないので、`getAllKeys` と `clear` はない。
import { Storage } from "ruvo/storage";

type Callback<T> = (error: unknown, result?: T) => void;

/** 古い形の関数の引数にも、結果を知らせる。 */
function report<T>(work: Promise<T>, callback?: Callback<T>): Promise<T> {
	if (callback) {
		work.then((result) => callback(null, result), (error) => callback(error));
	}

	return work;
}

const AsyncStorage = {
	getItem(key: string, callback?: Callback<string | null>): Promise<string | null> {
		return report(Storage.get(key), callback);
	},
	setItem(key: string, value: string, callback?: Callback<void>): Promise<void> {
		return report(Storage.set(key, value), callback);
	},
	removeItem(key: string, callback?: Callback<void>): Promise<void> {
		return report(Storage.remove(key), callback);
	},
	multiGet(
		keys: readonly string[],
		callback?: Callback<[string, string | null][]>,
	): Promise<[string, string | null][]> {
		return report(
			Promise.all(keys.map(async (key): Promise<[string, string | null]> => [key, await Storage.get(key)])),
			callback,
		);
	},
	/** 一件ずつ書くので、途中の失敗では一部だけが残る。 */
	multiSet(pairs: readonly (readonly [string, string])[], callback?: Callback<void>): Promise<void> {
		return report(
			(async () => {
				for (const [key, value] of pairs) {
					await Storage.set(key, value);
				}
			})(),
			callback,
		);
	},
	multiRemove(keys: readonly string[], callback?: Callback<void>): Promise<void> {
		return report(
			(async () => {
				for (const key of keys) {
					await Storage.remove(key);
				}
			})(),
			callback,
		);
	},
};

export default AsyncStorage;
