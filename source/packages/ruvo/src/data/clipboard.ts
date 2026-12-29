// クリップボードの読み書き。ブラウザが拒否した場合にも理由を返す。
import { byteLength, DeviceError, deviceError, host, submit, task, takeGesture } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { runtime } from "ruvo/runtime";
import { prompt } from "ruvo/prompt";
import { decodeBase64, encodeBase64, MAX_BYTES } from "ruvo/file-data";

type WebItem = {
	types: string[];
	getType(type: string): Promise<{ size: number; arrayBuffer(): Promise<ArrayBuffer> }>;
};
type Browser = {
	isSecureContext?: boolean;
	navigator?: {
		userActivation?: { isActive: boolean };
		clipboard?: {
			writeText(text: string): Promise<void>;
			readText?(): Promise<string>;
			read?(): Promise<ArrayLike<WebItem>>;
			write?(items: unknown[]): Promise<void>;
		};
	};
	ClipboardItem?: new (items: Record<string, unknown>) => unknown;
	Blob: new (parts: Uint8Array[], options: { type: string }) => unknown;
};

/** DOM の型がないアプリでもブラウザで提供される書き込み機能だけを使う。 */
function webClipboard() {
	const browser = globalThis as unknown as Browser;
	const clipboard = browser.navigator?.clipboard;

	if (browser.isSecureContext === false || typeof clipboard?.writeText !== "function") {
		return;
	}

	return clipboard;
}

/** 読み取りと画像に対応する環境か。 */
function readable(): boolean {
	try {
		const info = host()?.hostInfo;

		return info?.name === "web"
			? typeof webClipboard()?.read === "function"
			: info?.clipboardRead === true;
	} catch {
		return false;
	}
}

/** ブラウザの画像を PNG のバイト列で読む。画像がなければ null。 */
async function webImage(): Promise<Uint8Array | null> {
	const items = await webClipboard()!.read!();

	for (const item of Array.from(items)) {
		if (item.types.includes("image/png")) {
			const blob = await item.getType("image/png");

			if (blob.size > MAX_BYTES) {
				throw new DeviceError("too_large");
			}

			return new Uint8Array(await blob.arrayBuffer());
		}
	}

	return null;
}

/** 押下一回につき一度、ホストかブラウザに依頼する。 */
function request<T>(
	args: () => string[], browser: () => Promise<T>, read: (value: string | null) => T,
): DeviceTask<T> {
	let prepared: string[] = [];

	return prompt<T>(() => {
		prepared = args();

		if (!readable()) {
			throw new DeviceError("unavailable");
		}
	}, (finish, fail) => {
		const engine = host()!;

		if (engine.hostInfo?.name === "web") {
			browser().then(finish, (error: unknown) => fail(deviceError(error)));
			return;
		}

		return submit(engine, "service", prepared, {
			finish: (value) => {
				try {
					finish(read(value));
				} catch (error) {
					fail(deviceError(error));
				}
			},
			fail,
		});
	});
}

export const Clipboard = {
	/** 文字列と画像を読み、画像を書けるかを返す。中身は読まない。 */
	isReadable: readable,
	/** 文字列を読む。なければ null。OS が利用者に許可を求めることがある。 */
	readText(): DeviceTask<string | null> {
		return request(() => ["readClipboard", "text"],
			() => webClipboard()!.readText!(), (value) => value);
	},
	/** 画像を PNG のバイト列で読む。なければ null。 */
	readImage(): DeviceTask<Uint8Array | null> {
		return request(() => ["readClipboard", "image"], webImage,
			(value) => value === null ? null : decodeBase64(value));
	},
	/** 4 MiB までの PNG を書く。 */
	writeImage(png: Uint8Array): DeviceTask<void> {
		let data = "";

		return request<void>(() => {
			if (!(png instanceof Uint8Array) || png[0] !== 0x89 || png[1] !== 0x50) {
				throw new DeviceError("invalid");
			}

			if (png.length > MAX_BYTES) {
				throw new DeviceError("too_large");
			}

			data = encodeBase64(png);
			return ["writeClipboardImage", data];
		}, () => {
			const browser = globalThis as unknown as Browser;
			const blob = new browser.Blob([decodeBase64(data)], { type: "image/png" });

			return webClipboard()!.write!([new browser.ClipboardItem!({ "image/png": blob })]);
		}, () => undefined);
	},
	/** 書き込み機能を確認する。利用者のクリップボードは読み取らない。 */
	isAvailable(): boolean {
		try {
			const info = host()?.hostInfo;

			return info?.name === "web" ? !!webClipboard() : !!info?.clipboardWrite;
		} catch {
			return false;
		}
	},
	/** ボタンを押すなどの操作から文字列を一度だけコピーする。 */
	writeText(text: string): DeviceTask<void> {
		const gesture = runtime.gesture;

		return task<void>((finish, fail) => {
			if (typeof text !== "string" || text.includes("\0")) {
				throw new DeviceError("invalid");
			}

			if (byteLength(text, 65536) > 65536) {
				throw new DeviceError("too_large");
			}

			const engine = host();
			const info = engine?.hostInfo;

			if (info?.name === "web") {
				const web = webClipboard();

				if (!web) {
					throw new DeviceError("unavailable");
				}

				takeGesture(gesture, "copy");
				const browser = globalThis as unknown as Browser;

				if (browser.navigator?.userActivation?.isActive === false) {
					throw new DeviceError("denied");
				}

				web.writeText(text).then(() => finish(), (error: unknown) => fail(deviceError(error)));
				return;
			}

			if (!engine || !info?.clipboardWrite) {
				throw new DeviceError("unavailable");
			}

			takeGesture(gesture, "copy");
			return submit(engine, "device", ["copy", text], { finish: () => finish(), fail });
		});
	},
};
