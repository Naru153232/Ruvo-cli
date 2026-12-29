// ruvo/suspense。部品の遅延読み込みと、Suspense で待てる読み込み結果の保存。
import { message } from "ruvo/messages";
import { untracked } from "ruvo/reactive";
import { jsx, Suspended } from "ruvo/jsx-runtime";
import type { Component } from "ruvo/jsx-runtime";
import { createCell } from "ruvo/state";
import type { State } from "ruvo/runtime";

export type LazyComponent<P> = Component<P> & {
	/** 表示する前に読み込んでおく。 */
	preload(): Promise<void>;
};

type Loaded<P> = { component?: Component<P>; error?: { value: unknown } };

/**
 * `lazy(() => import("./Settings"))` のように書き、初めて表示するときにモジュールを読み込む。
 * 部品の中ではなく、ファイルの直下で呼ぶ。
 */
export function lazy<P extends object = {}>(
	load: () => Promise<{ default: Component<P> }>,
): LazyComponent<P> {
	const status = createCell<Loaded<P>>({});
	let pending: Promise<void> | undefined;

	/** 一度だけ読み込み、結果を状態に入れる。 */
	const preload = (): Promise<void> =>
		(pending ??= Promise.resolve()
			.then(load)
			.then(
				(module) => {
					if (typeof module.default !== "function") {
						throw new Error(message("suspense.lazy"));
					}

					status.value = { component: module.default };
				},
			)
			.catch((error: unknown) => {
				status.value = { error: { value: error } };
			}));

	/** 読み込み済みなら部品を表示し、まだなら Suspense に待たせる。 */
	const Lazy = (props: P) => {
		const { component, error } = status.value;

		if (error) {
			throw error.value;
		}

		if (component) {
			return jsx(component, props as Record<string, any>);
		}

		void preload();
		throw new Suspended(() => void status.value);
	};

	return Object.assign(Lazy, { preload });
}

export type ResourceCache<T, K> = {
	/** `key` の値を返す。読み込み中は Suspense、失敗は ErrorBoundary に任せる。 */
	read(key: K): T;
	/** 表示する前に読み込みを始める。 */
	preload(key: K): void;
	/** 読み直す。`key` を省くと保存したものをすべて読み直す。読み直す間は前の値を表示する。 */
	reload(key?: K): void;
	/** 保存した値を捨てる。`key` を省くとすべて捨てる。次に `read` すると読み直す。 */
	remove(key?: K): void;
};

type Status<T> = { ready: boolean; data?: T; error?: { value: unknown } };
type Entry<T> = { status: State<Status<T>>; version: number };

/**
 * 読み込み結果を key ごとに保存する。部品が作り直されても読み込みをやり直さないよう、
 * ファイルの直下で呼ぶ。
 */
export function createResource<T, K = void>(load: (key: K) => Promise<T>): ResourceCache<T, K> {
	const entries = new Map<K, Entry<T>>();

	/** 読み込みを始める。後から始めた読み込みがあれば、前の結果は捨てる。 */
	function start(key: K, entry: Entry<T>): void {
		const version = ++entry.version;

		void Promise.resolve()
			.then(() => load(key))
			.then(
				(data) => {
					if (version === entry.version) {
						entry.status.value = { ready: true, data };
					}
				},
				(error: unknown) => {
					if (version === entry.version) {
						entry.status.value = { ...entry.status.value, error: { value: error } };
					}
				},
			);
	}

	/** `key` の保存場所を返す。なければ作って読み込みを始める。 */
	function find(key: K): Entry<T> {
		let entry = entries.get(key);

		if (!entry) {
			entry = { status: createCell<Status<T>>({ ready: false }), version: 0 };
			entries.set(key, entry);
			start(key, entry);
		}

		return entry;
	}

	return {
		read(key) {
			const entry = find(key);
			const { ready, data, error } = entry.status.value;

			if (error) {
				throw error.value;
			}

			if (ready) {
				return data as T;
			}

			throw new Suspended(() => void entry.status.value);
		},
		preload(key) {
			find(key);
		},
		remove(...keys) {
			const targets = keys.length ? [keys[0] as K] : [...entries.keys()];

			for (const key of targets) {
				const entry = entries.get(key);

				if (entry) {
					entries.delete(key);
					// 読み込み中の結果は捨てる。表示中の部品は、描き直して読み直す。
					entry.version++;
					entry.status.value = { ready: false };
				}
			}
		},
		reload(...keys) {
			const targets = keys.length ? [keys[0] as K] : [...entries.keys()];

			for (const key of targets) {
				const entry = entries.get(key);

				if (entry) {
					untracked(() => {
						entry.status.value = { ...entry.status.value, error: undefined };
					});
					start(key, entry);
				}
			}
		},
	};
}
