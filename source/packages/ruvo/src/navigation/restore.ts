// ネイティブの画面履歴を端末に保存し、次の起動で読み戻す。Web では URL と履歴を使う。
import { DeviceError, host } from "ruvo/operation";
import { runtime } from "ruvo/runtime";
import { Storage } from "ruvo/storage";

/** 画面履歴を保存する設定のキー。アプリの設定と同じ保存先に入る。 */
const KEY = "ruvo.router.history";

export type Keeper = {
	/** 最新の履歴を予約する。書き込み中なら、終わってから最後の一件だけを書く。 */
	save(text: string): void;
	/** リンクで開いた画面を優先し、保存した履歴を今回は使わない。 */
	skip(): void;
	/** 読み取りの途中で画面が破棄された場合に、遅れて届く結果と未保存の履歴を捨てる。 */
	close(): void;
};

/** 壊れた記録は、保存されていない場合と同じに扱う。 */
function parse(text: string): unknown {
	try {
		return JSON.parse(text);
	} catch {
		return undefined;
	}
}

/** この端末で、画面履歴を保存する対象かを返す。 */
function supported(): boolean {
	return host()?.hostInfo?.name !== "web" && Storage.isAvailable();
}

/** 保存した履歴を消す。先に始めた書き込みの後に処理されるので、記録は残らない。 */
export function forgetHistory(): void {
	runtime.historyRead = true;

	if (supported()) {
		Storage.remove(KEY).then(undefined, () => undefined);
	}
}

/**
 * 保存先のあるネイティブホストだけで履歴を保つ。`apply` は起動後に一度だけ呼ぶ。
 * 読み終えるまでは書き込まず、前回の履歴を最初の画面で上書きしない。
 */
export function keepHistory(apply: (value: unknown) => void): Keeper | undefined {
	if (!supported()) {
		return;
	}

	let ready = runtime.historyRead === true;
	let wanted = true;
	let closed = false;
	let writing = false;
	let next: string | undefined;
	let saved: string | null = null;

	/** 大きすぎる履歴は保存できない。次の起動で古い画面を開かないよう、前の記録も消す。 */
	async function store(text: string): Promise<void> {
		try {
			await Storage.set(KEY, text);
			saved = text;
		} catch (error) {
			saved = null;

			if (error instanceof DeviceError && error.code === "too_large") {
				await Storage.remove(KEY);
			}
		}
	}

	/** 同時に一件だけ書く。失敗しても画面の操作は続け、次の移動で書き直す。 */
	function write(): void {
		const text = next;

		if (!ready || writing || text === undefined) {
			return;
		}

		next = undefined;

		if (text === saved) {
			return;
		}

		writing = true;

		/** 書き込みの間に届いた、最後の履歴へ進む。 */
		const done = (): void => {
			writing = false;
			write();
		};

		store(text).then(done, done);
	}

	/** 読み取りの結果を一度だけ反映し、保留していた書き込みを始める。 */
	function finish(text: string | null): void {
		// 結果を使えないまま破棄された場合は、次に表示する Router が読み直す。
		if (closed) {
			return;
		}

		runtime.historyRead = true;
		saved = text;

		try {
			if (wanted && text !== null) {
				apply(parse(text));
			}
		} finally {
			ready = true;
			write();
		}
	}

	if (!ready) {
		void Storage.get(KEY).then(finish, () => finish(null));
	}

	return {
		save(text: string): void {
			// 破棄した画面からの呼び出しで、新しい画面の記録を上書きしない。
			if (closed) {
				return;
			}

			next = text;
			write();
		},
		skip(): void {
			wanted = false;
		},
		close(): void {
			closed = true;
			// 読み終える前の仮の画面や、消した後の履歴を書き込まない。
			next = undefined;
		},
	};
}
