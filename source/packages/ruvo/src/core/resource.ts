// ruvo/resource。非同期の読み込みを、値、失敗、読み込み中の状態としてコンポーネントで扱う。
import { message } from "ruvo/messages";
import { Suspended } from "ruvo/jsx-runtime";
import { renderingScope, useEffect, useState } from "ruvo/state";

export type Resource<T> = {
	/** 最後に成功した値。読み直している間も残す。 */
	readonly data: T | undefined;
	/** 直前の読み込みで投げられた値。成功するか読み直すと undefined。 */
	readonly error: unknown;
	readonly loading: boolean;
	/** 同じ条件で読み直す。 */
	reload(): void;
	/**
	 * 値を返す。最初の読み込み中は `<Suspense>` の fallback を表示させ、失敗は
	 * ErrorBoundary に届ける。`useResource` を呼んだ部品より下の部品で呼ぶ。
	 */
	read(): T;
};

type Status<T> = { data: T | undefined; error: unknown; loading: boolean };

/** 古い読み込みを止める合図。`fetch` などに渡せない環境でも、`aborted` は確認できる。 */
export type LoadSignal = { readonly aborted: boolean };

/**
 * `deps` が変わるたびに読み込む。後から始めた読み込みがあれば、前の結果は捨てる。
 * コンポーネントの中で、毎回同じ順序で呼ぶ。
 */
export function useResource<T>(
	load: (signal: LoadSignal) => Promise<T>,
	deps: readonly unknown[] = [],
): Resource<T> {
	const [status, setStatus] = useState<Status<T>>({
		data: undefined,
		error: undefined,
		loading: true,
	});
	const [version, setVersion] = useState(0);
	const owner = renderingScope();

	useEffect(() => {
		const signal = { aborted: false };

		/** 中止していない読み込みの結果だけを反映する。 */
		async function run(): Promise<void> {
			setStatus((previous) => ({ data: previous.data, error: undefined, loading: true }));

			try {
				const data = await load(signal);

				if (!signal.aborted) {
					setStatus({ data, error: undefined, loading: false });
				}
			} catch (error) {
				if (!signal.aborted) {
					setStatus((previous) => ({ data: previous.data, error, loading: false }));
				}
			}
		}

		void run();

		return () => {
			signal.aborted = true;
		};
	}, [version, ...deps]);

	return {
		data: status.data,
		error: status.error,
		loading: status.loading,
		reload: () => setVersion((previous) => previous + 1),
		read: () => {
			// 呼んだ部品が待つと state ごと作り直され、読み込みが始まらない。
			if (renderingScope() === owner) {
				throw new Error(message("resource.outside"));
			}

			if (status.data !== undefined) {
				return status.data;
			}

			if (status.loading) {
				throw new Suspended();
			}

			if (status.error !== undefined) {
				throw status.error;
			}

			return status.data as T;
		},
	};
}
