// Web とテスト用の文字列ストア。キーと値に Rust 側と同じ UTF-8 の上限を適用する。
import { DeviceError, byteLength } from "ruvo/operation";

type Dictionary = Record<string, string>;
export type DataStore = {
	read(): string | null;
	write(data: string): void;
};
export type Request = { method: "get" | "remove"; key: string } |
	{ method: "set"; key: string; value: string };

/** アプリが渡した引数を、送信やファイル操作より先に確認する。 */
export function validate(op: Request): void {
	if (
		typeof op.key !== "string" ||
		!op.key.trim() ||
		/[\u0000-\u001f\u007f-\u009f]/.test(op.key)
	) {
		throw new DeviceError("invalid");
	}

	if (byteLength(op.key, 96) > 96) {
		throw new DeviceError("too_large");
	}

	if (op.method === "set") {
		if (typeof op.value !== "string") {
			throw new DeviceError("invalid");
		}

		if (byteLength(op.value, 65536) > 65536) {
			throw new DeviceError("too_large");
		}
	}
}

/** 保存先や型を信頼しない。__proto__ も文字列のキーとして扱う。 */
function decode(source: string | null): Dictionary {
	const data: Dictionary = Object.create(null);

	if (source === null) {
		return data;
	}

	try {
		if (byteLength(source, 1048576) > 1048576) {
			throw new DeviceError("corrupt");
		}

		const parsed: unknown = JSON.parse(source);

		if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)
			|| Object.keys(parsed).length > 256) {
			throw new DeviceError("corrupt");
		}

		for (const [key, value] of Object.entries(parsed)) {
			validate({ method: "set", key, value });
			data[key] = value;
		}

		return data;
	} catch {
		throw new DeviceError("corrupt");
	}
}

/** 必要な変更の場合だけ辞書全体を差し替える。 */
export function apply(store: DataStore, request: Request): string | null {
	const data = decode(store.read());
	const { key } = request;

	if (request.method === "get") {
		return data[key] ?? null;
	}

	if (request.method === "set") {
		if (data[key] === request.value) {
			return null;
		}

		data[key] = request.value;
	} else {
		if (!(key in data)) {
			return null;
		}

		delete data[key];
	}

	const bytes = JSON.stringify(data);

	if (Object.keys(data).length > 256 || byteLength(bytes, 1048576) > 1048576) {
		throw new DeviceError("too_large");
	}

	store.write(bytes);
	return null;
}

type Local = {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
};

/** 同じオリジンで複数の配布先を使えるよう、パスごとに別の名前で保存する。 */
export function browserStore(scope?: string): DataStore | undefined {
	const browser = globalThis as unknown as { localStorage?: Local; location?: { pathname: string } };
	const storage = browser.localStorage;

	if (!storage || !browser.location) {
		return;
	}

	const path = browser.location.pathname.replace(/\/index\.html$/, "/");
	const key = scope ? "ruvo.dev.settings.v1:" + scope : "ruvo.settings.v1:" + path;

	return {
		/** このアプリの一つのキーだけを読む。 */
		read: () => storage.getItem(key),
		/** ほかのアプリのキーには触れない。 */
		write: (data) => storage.setItem(key, data),
	};
}
