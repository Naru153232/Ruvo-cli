// PDF とプレビューに渡すファイルの指定を検査し、中身を Base64 で読む。
import { encodeBase64, validateName } from "ruvo/file-data";
import { perform } from "ruvo/file-web";
import { DeviceError, deviceError, host, submit, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

/**
 * 読むファイル。文字列は import した素材か URL、`file` は `ruvo/files` に保存した名前、
 * `data` は中身そのもの。
 */
export type DocumentSource =
	| string
	| { file: string }
	| { data: Uint8Array; name?: string };

/** 読み終えたファイル。 */
export type Document = { name: string; data: string };

/** 中身の上限。Engine の NativeCall::args_limit と合わせる。 */
const MAX_DOCUMENT = 8 * 1024 * 1024;

/** import した素材の値の前置き。ruvo-protocol の ASSET_PREFIX と合わせる。 */
const ASSET = "ruvo-asset:";

/** 通信で読む指定なら、その URL を返す。http を許すかは Engine とホストが決める。 */
export function remoteAddress(source: DocumentSource): string | null {
	return typeof source === "string" && isWebAddress(source) ? source : null;
}

/** 空白のない http か https の URL か。 */
export function isWebAddress(text: unknown): text is string {
	return typeof text === "string" && text.length <= 8192 && /^https?:\/\/[^\s/?#]+\S*$/i.test(text);
}

/** 同じファイルを指すかを比べる値。中身を直接渡したときは、配列そのもので比べる。 */
export function documentKey(source: DocumentSource): unknown {
	if (typeof source === "string") {
		return source;
	}

	return source && "file" in source ? `file:${source.file}` : source?.data;
}

/** アプリに保存したファイルを読む。`ruvo/files` を使うアプリにだけ、読む機能が入っている。 */
function readFile(name: string): DeviceTask<Document> {
	return task<Document>((finish, fail) => {
		const engine = host();

		validateName(name);

		/** まだ保存していない名前は、読めないファイルとして扱う。 */
		function receive(data: string | null): void {
			if (data === null) {
				fail(new DeviceError("io"));
			} else {
				finish({ name, data });
			}
		}

		if (engine?.hostInfo?.name === "web") {
			return perform(engine.storageScope, ["readBytes", name], receive, fail);
		}

		if (!engine?.hostInfo?.files) {
			throw new DeviceError("unavailable");
		}

		return submit(engine, "storage", ["readBytes", name], { finish: receive, fail });
	});
}

/** import した素材を、Engine から受け取る。 */
function readAsset(source: string): DeviceTask<Document> {
	return task<Document>((finish, fail) => {
		const engine = host();

		if (!source.startsWith(ASSET)) {
			throw new DeviceError("invalid");
		}

		if (!engine) {
			throw new DeviceError("unavailable");
		}

		return submit(engine, "service", ["readAsset", source], {
			finish(data) {
				if (data === null) {
					fail(new DeviceError("io"));
				} else {
					const path = source.slice(ASSET.length);

					finish({ name: path.slice(path.lastIndexOf("/") + 1), data });
				}
			},
			fail,
		});
	});
}

/** URL 以外の指定を読む。 */
export function readDocument(source: DocumentSource): DeviceTask<Document> {
	if (typeof source === "string") {
		return readAsset(source);
	}

	if (source && "file" in source) {
		return readFile(source.file);
	}

	return task<Document>((finish, fail) => {
		if (!(source?.data instanceof Uint8Array)) {
			throw new DeviceError("invalid");
		}

		if (source.data.length > MAX_DOCUMENT) {
			throw new DeviceError("too_large");
		}

		try {
			finish({ name: source.name ?? "", data: encodeBase64(source.data) });
		} catch (error) {
			fail(deviceError(error));
		}
	});
}
