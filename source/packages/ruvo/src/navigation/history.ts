// Web のフラグメントと履歴を同期する。ネイティブホストには DOM 型や URL API を要求しない。
import { restore, snapshot, stack, start, top } from "ruvo/navigation";
import type { Navigation } from "ruvo/navigation";
import { match } from "ruvo/routes";
import type { Definition } from "ruvo/routes";

type Browser = {
	location: { hash: string; pathname?: string; search?: string };
	history: {
		state: unknown;
		replaceState(data: unknown, title: string, url: string): void;
		pushState(data: unknown, title: string, url: string): void;
		go(delta: number): void;
	};
	addEventListener(type: string, handler: () => void): void;
	removeEventListener(type: string, handler: () => void): void;
};
type Page = { nav: Navigation; depth: number };
export type HistorySync = {
	write(nav: Navigation, mode: "push" | "replace" | "reset"): void;
	back(steps: number): boolean;
	/** ブラウザが戻り終わる前なら、操作を順番待ちにして true を返す。 */
	defer(run: () => void): boolean;
	close(): void;
};

/** ブラウザ以外、または履歴の利用を許可されない環境ではアプリ内だけで遷移する。 */
function browser(): Browser | undefined {
	const host = globalThis as unknown as Partial<Browser>;

	try {
		if (host.location && host.history && host.addEventListener && host.removeEventListener) {
			return host as Browser;
		}
	} catch {
		return;
	}

	return;
}

/** ほかのライブラリが用意した履歴のプロパティを残す。 */
function fields(value: unknown): Record<string, unknown> {
	if (!value || typeof value !== "object" || Array.isArray(value)) {
		return {};
	}

	return value as Record<string, unknown>;
}

/** アドレス欄のパスと保存された先頭画面の両方が一致する場合だけ履歴を復元する。 */
function page(host: Browser, routes: Definition[], prior?: Navigation): Page | undefined {
	const path = match(routes, host.location.hash.slice(1))?.path;

	if (!path) {
		return;
	}

	const saved = fields(fields(host.history.state).__ruvoNavigation);
	const nav = restore(saved.snapshot, routes, prior);

	if (!nav || top(nav).path !== path) {
		return { nav: start(path), depth: 0 };
	}

	const count = saved.depth;
	const depth = typeof count === "number" && Number.isInteger(count)
		&& count >= 0 && count < stack(nav).length ? count : 0;

	return { nav, depth };
}

/** ブラウザでリンクを直接開いたとき、または更新したときの初期表示を決める。 */
export function initialPage(routes: Definition[]): Navigation | undefined {
	const host = browser();

	return host && page(host, routes)?.nav;
}

/** 戻る・進むと手動のハッシュ変更を監視し、解除手段を返す。 */
export function connectHistory(
	routes: () => Definition[],
	current: () => Navigation,
	apply: (nav: Navigation) => void,
): HistorySync | undefined {
	const host = browser();

	if (!host) {
		return;
	}

	const { history } = host;
	let depth = page(host, routes())?.depth ?? 0;
	let pending = false;
	let listening = true;
	/** 戻り終わるまで待たせている移動。 */
	const waiting: (() => void)[] = [];

	/** 画面の追加だけ履歴に積む。置換やタブ選択ではブラウザの行数を増やさない。 */
	function write(nav: Navigation, mode: "push" | "replace" | "reset"): void {
		if (!listening) {
			return;
		}

		depth = mode === "push" ? depth + 1 : mode === "reset" ? 0 : depth;

		try {
			const data = { ...fields(history.state), __ruvoNavigation: { depth, snapshot: snapshot(nav) } };
			// index.html の <base> があると、"#" だけの URL は ? より後を失う。
			const { pathname = "", search = "" } = host!.location;
			const url = (search ? pathname + search : "") + "#" + top(nav).path;

			if (mode === "push") {
				history.pushState(data, "", url);
			} else {
				history.replaceState(data, "", url);
			}
		} catch {
			// 埋め込み環境で拒否されても現在の画面を維持し、ブラウザをさかのぼらない。
			depth = 0;
		}
	}

	/** history.go の完了は popstate で知る。適用してから、待たせた移動を順に行う。 */
	function arrive(): void {
		pending = false;
		receive();

		// 待たせた移動がまた戻る場合は、次の popstate まで残りを持ち越す。
		while (listening && !pending && waiting.length) {
			waiting.shift()!();
		}
	}

	/** 直前の遷移の hashchange が後から届いても、戻り終わったとは扱わない。 */
	function change(): void {
		if (!pending) {
			receive();
		}
	}

	/** history.go は後で動くため、先に履歴を積むと積んだ項目から戻ってしまう。 */
	function defer(run: () => void): boolean {
		if (!listening || !pending) {
			return false;
		}

		waiting.push(run);
		return true;
	}

	/** 同じ遷移で popstate と hashchange の両方が届いても一回だけ適用する。 */
	function receive(): void {
		if (!listening || !host) {
			return;
		}

		const before = current();
		const next = page(host, routes(), before);

		if (!next) {
			write(before, "reset");
			return;
		}

		depth = next.depth;

		if (JSON.stringify(snapshot(before)) !== JSON.stringify(snapshot(next.nav))) {
			apply(next.nav);
		}

		write(next.nav, "replace");
	}

	/** アプリが追加した分だけ戻る。最初のリンクより前には移動しない。 */
	function back(steps: number): boolean {
		if (!listening || steps < 1 || steps > depth) {
			return false;
		}

		try {
			pending = true;
			history.go(-steps);
			return true;
		} catch {
			pending = false;
			return false;
		}
	}

	/** コンポーネントの破棄時に、古い履歴のイベントが届かないようにする。 */
	function close(): void {
		listening = false;
		waiting.length = 0;
		host?.removeEventListener("popstate", arrive);
		host?.removeEventListener("hashchange", change);
	}

	host.addEventListener("popstate", arrive);
	host.addEventListener("hashchange", change);
	write(current(), "replace");
	return { write, back, defer, close };
}
