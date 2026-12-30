// ruvo/files。アプリ内の下書きや画像などを、テキストかバイト列のファイルとして保存する。
import { DeviceError, deviceError, host, submit, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import {
	decodeBase64, encodeBase64, MAX_BYTES, memory, names, validate, writeMethod,
} from "ruvo/file-data";
import type { Request, WriteOptions } from "ruvo/file-data";
import { available, perform } from "ruvo/file-web";

export { DeviceError } from "ruvo/operation";
export type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
export type { WriteOptions } from "ruvo/file-data";

export type TextFileSystem = {
	isAvailable(): boolean;
	list(): DeviceTask<string[]>;
	readText(name: string): DeviceTask<string | null>;
	writeText(name: string, text: string, options?: WriteOptions): DeviceTask<void>;
	/** 直前の本文が一致した場合だけ保存。独自の保存先は対応する場合だけ実装する。 */
	compareAndSwapText?(name: string, expected: string | null, text: string): DeviceTask<boolean>;
	/** 画像などを最大 4 MiB のバイト列で読む。未作成のときは null。 */
	readBytes(name: string): DeviceTask<Uint8Array | null>;
	writeBytes(name: string, data: Uint8Array, options?: WriteOptions): DeviceTask<void>;
	remove(name: string): DeviceTask<void>;
};

/** ネイティブ、ブラウザ、テストの実行先を選び、結果を API の型に統一する。 */
function create(mock?: Map<string, string>): Required<TextFileSystem> {
	/** 保存先の確認と実際の操作は、引数と中止の検査を通ってから行う。 */
	function execute<T>(
		request: Request | (() => Request), result: (data: string | null) => T,
	): DeviceTask<T> {
		return task<T>((finish, fail) => {
			const op = typeof request === "function" ? request() : request;

			validate(op);
			/** 遅れて届いた応答に異常があっても、呼び出した Promise は必ず完了させる。 */
			function receive(value: string | null): void {
				try {
					finish(result(value));
				} catch (error) {
					fail(deviceError(error));
				}
			}

			if (mock) {
				return receive(memory(mock, op));
			}

			const engine = host();

			if (engine?.hostInfo?.name === "web") {
				return perform(engine.storageScope, op, receive, fail);
			}

			if (!engine?.hostInfo?.files) {
				throw new DeviceError("unavailable");
			}

			return submit(engine, "storage", op, { finish: receive, fail });
		});
	}
	return {
		/** 操作自体が提供されているか。OS が書き込みを許すかは実行時に分かる。 */
		isAvailable(): boolean {
			if (mock) {
				return true;
			}

			const info = host()?.hostInfo;

			return info?.name === "web" ? available() : !!info?.files;
		},
		/** UTF-16 の順に並べた表示名を新しい配列で返す。 */
		list: () => execute(["listFiles"], names),
		/** 未作成のときは null。空のファイルは空文字列。 */
		readText: (name) => execute(["readText", name], (value) => value),
		/** 既定では新規作成のみ。同名ファイルの更新には overwrite を指定する。 */
		writeText(name, text, options) {
			const method = writeMethod(options);

			if (!method) {
				return task<void>(() => { throw new DeviceError("invalid"); });
			}

			return execute([method, name, text], () => undefined);
		},
		/** 同一の保存先を使う別の実行環境と競合したときは変更せず false を返す。 */
		compareAndSwapText(name, expected, text) {
			return execute(["compareAndSwapText", name, text, expected], (value) => value === "1");
		},
		/** 返す配列は呼び出しごとに新しい。 */
		readBytes: (name) => execute(["readBytes", name],
			(value) => value === null ? null : decodeBase64(value)),
		/** 呼び出した時点の内容を固定してから保存する。 */
		writeBytes(name, data, options) {
			const method = writeMethod(options);

			if (!method || !(data instanceof Uint8Array) || data.length > MAX_BYTES) {
				const code = method && data instanceof Uint8Array ? "too_large" : "invalid";

				return task<void>(() => { throw new DeviceError(code); });
			}

			const bytes = method === "writeText" ? "writeBytes" : "overwriteBytes";
			let copy: Uint8Array;

			try {
				// Buffer の slice は元と領域を共有する。渡された範囲だけを複製する。
				copy = new Uint8Array(data);
			} catch {
				return task<void>(() => { throw new DeviceError("invalid"); });
			}

			// その場で中止した場合には Base64 の文字列を作らない。
			return execute(() => [bytes, name, encodeBase64(copy)], () => undefined);
		},
		/** 既に存在しない場合も成功とする。 */
		remove: (name) => execute(["removeFile", name], () => undefined),
	};
}

/** アプリ専用の保存領域。端末上の任意のパスを渡すことはできない。 */
export const FileSystem: Required<TextFileSystem> = create();

/** 実際のファイルを作らず、インスタンス単位で独立した内容を持つ。 */
export function createMemoryFileSystem(): Required<TextFileSystem> {
	return create(new Map());
}
