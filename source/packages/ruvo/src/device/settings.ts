// 画面とウィンドウの設定を重ね、指定を解除した順にかかわらず残った設定へ戻す。
import { host } from "ruvo/operation";

/** 項目は既定値にあるものだけを使い、後から登録した指定を優先する。 */
export function settings<T extends object>(
	name: "screen" | "window", defaults: T,
): (request: Partial<T>) => () => void {
	const keys = Object.keys(defaults) as Array<keyof T>;
	const requests = new Set<Partial<T>>();
	let sent = defaults;

	/** 有効な指定を項目ごとに重ね、変わったときだけホストに渡す。 */
	function update(): void {
		const next = { ...defaults };

		for (const request of requests) {
			for (const key of keys) {
				next[key] = request[key] ?? next[key];
			}
		}

		if (keys.some((key) => next[key] !== sent[key])) {
			host()?.commit([[name, 0, next]]);
			sent = next;
		}
	}

	// 開発中にこのモジュールの利用元を入れ替えたら、古い指定をまとめて外す。
	host()?.onDispose?.(() => {
		requests.clear();
		update();
	});

	/** 検証済みの指定を 1 件登録し、その指定だけを一度取り消せるようにする。 */
	return (request) => {
		requests.add(request);

		try {
			update();
		} catch (error) {
			requests.delete(request);
			throw error;
		}

		return () => {
			if (requests.delete(request)) {
				update();
			}
		};
	};
}
