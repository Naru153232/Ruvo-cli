// ブラウザがオリジンごとに管理する専用ファイル領域。利用者の通常のフォルダは開かない。
import { DeviceError, deviceError, host } from "ruvo/operation";
import type { Fail, Finish } from "ruvo/operation";
import {
	decodeBase64, encodeBase64, MAX_BYTES, MAX_FILES, MAX_NAME, MAX_TEXT, validateName,
} from "ruvo/file-data";
import type { Request } from "ruvo/file-data";

type Writer = {
	write(content: string | Uint8Array): Promise<void>;
	close(): Promise<void>;
	abort(): Promise<void>;
};
type Handle = {
	getFile(): Promise<{ size: number; arrayBuffer(): Promise<ArrayBuffer> }>;
	createWritable(): Promise<Writer>;
};
type Directory = {
	getDirectoryHandle(name: string, options: { create: true }): Promise<Directory>;
	getFileHandle(name: string, options?: { create: true }): Promise<Handle>;
	removeEntry(name: string): Promise<void>;
	entries(): AsyncIterable<[string, { kind: string }]>;
};
type Controller = { signal: { aborted: boolean }; abort(): void };
type Browser = {
	isSecureContext?: boolean;
	location: { pathname: string };
	navigator: {
		storage: { getDirectory(): Promise<Directory> };
		locks: { request<T>(name: string, options: { signal: unknown }, run: () => Promise<T>): Promise<T> };
	};
	AbortController: new () => Controller;
	FileSystemFileHandle: { prototype: Handle };
	TextEncoder: new () => { encode(text: string): Uint8Array };
	TextDecoder: new (name: string, options: { fatal: true; ignoreBOM: true }) =>
		{ decode(bytes: Uint8Array | ArrayBuffer): string };
};

const web = globalThis as unknown as Browser;
const active = new Set<Controller>();

/** 書き込みと他のタブとの排他制御がそろっている場合だけ対応とする。 */
function supported(): boolean {
	return web.isSecureContext !== false && !!web.location
		&& typeof web.navigator?.storage?.getDirectory === "function"
		&& typeof web.navigator?.locks?.request === "function"
		&& typeof web.FileSystemFileHandle?.prototype?.createWritable === "function"
		&& !!web.AbortController && !!web.TextEncoder && !!web.TextDecoder;
}

/** 事前確認の例外は外へ出さず、実際の操作では権限エラーを区別する。 */
export function available(): boolean {
	try {
		return supported();
	} catch {
		return false;
	}
}

/** ファイル名と配布先をバイト単位で一意にする。 */
function encode(name: string): string {
	const bytes = new web.TextEncoder().encode(name);

	return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** 不正な UTF-8 は置換文字にせず、先頭の BOM は本文として残す。 */
function decode(bytes: Uint8Array | ArrayBuffer): string {
	try {
		return new web.TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
	} catch {
		throw new DeviceError("corrupt");
	}
}

/** 一時ファイルやこの実装で作成できない名前を除外する。 */
function displayName(file: string): string | undefined {
	if (file.length > MAX_NAME * 2 + 4 || !/^(?:[0-9a-f]{2})+\.txt$/.test(file)) {
		return;
	}

	const bytes = new Uint8Array((file.length - 4) / 2);

	for (let i = 0; i < bytes.length; i++) {
		bytes[i] = parseInt(file.slice(i * 2, i * 2 + 2), 16);
	}

	try {
		const name = decode(bytes);

		validateName(name);
		return name;
	} catch {
		return;
	}
}

/** 確定前の中止を確認する。 */
function check(token: Controller): void {
	if (token.signal.aborted) {
		throw new DeviceError("cancelled");
	}
}

/** 開発時のプロジェクトと配布先のパスを分け、長い名前は階層に分割する。 */
async function directory(scope: string, token: Controller): Promise<Directory> {
	if (scope.length > 4096) {
		throw new DeviceError("too_large");
	}

	let folder = await web.navigator.storage.getDirectory();
	const key = encode(scope);

	for (let i = 0; i < key.length; i += 120) {
		check(token);
		folder = await folder.getDirectoryHandle("ruvo-" + key.slice(i, i + 120), { create: true });
	}

	check(token);
	return folder.getDirectoryHandle("files-v1", { create: true });
}

/** ファイルの中身には触れず、表示名だけを集める。 */
async function list(folder: Directory, token: Controller): Promise<string[]> {
	const names: string[] = [];

	for await (const [file, item] of folder.entries()) {
		check(token);
		const name = displayName(file);

		if (name === undefined) {
			continue;
		}

		if (item.kind !== "file") {
			throw new DeviceError("corrupt");
		}

		if (names.length >= MAX_FILES) {
			throw new DeviceError("too_large");
		}

		names.push(name);
	}

	return names;
}

/** 保存先に存在しない場合だけ null を返す。権限や通信の失敗を未作成と混同しない。 */
async function lookup(folder: Directory, name: string): Promise<Handle | null> {
	try {
		return await folder.getFileHandle(name);
	} catch (error) {
		if (error instanceof Error && error.name === "NotFoundError") {
			return null;
		}

		throw error;
	}
}

/** close で内容を確定する。途中で失敗したら今回作った空のファイルだけを片付ける。 */
async function write(
	folder: Directory, name: string, previous: Handle | null, content: string | Uint8Array, token: Controller,
): Promise<void> {
	check(token);
	const handle = previous ?? await folder.getFileHandle(name, { create: true });
	let writer: Writer | undefined;

	try {
		check(token);
		writer = await handle.createWritable();
		await writer.write(content);
		check(token);
		await writer.close();
	} catch (error) {
		await writer?.abort().catch(() => {});

		if (!previous) {
			await folder.removeEntry(name).catch(() => {});
		}

		throw error;
	}
}

/** 既存の本文をサイズ確認後に取得する。比較時も通常の読み込みと同じ条件を使う。 */
async function read(handle: Handle | null, bytes: boolean): Promise<string | null> {
	if (!handle) {
		return null;
	}

	const file = await handle.getFile();

	if (file.size > (bytes ? MAX_BYTES : MAX_TEXT)) {
		throw new DeviceError(bytes ? "too_large" : "corrupt");
	}

	const content = await file.arrayBuffer();

	return bytes ? encodeBase64(new Uint8Array(content)) : decode(content);
}

/** 存在確認から確定まで同じオリジンの他の Ruvo タブを待たせる。 */
async function run(scope: string, op: Request, token: Controller): Promise<string | null> {
	const folder = await directory(scope, token);

	check(token);

	if (op[0] === "listFiles") {
		return JSON.stringify(await list(folder, token));
	}

	const name = encode(op[1]) + ".txt";
	const handle = await lookup(folder, name);

	check(token);

	switch (op[0]) {
		case "readText":
		case "readBytes":
			return read(handle, op[0] === "readBytes");
		case "removeFile":
			if (handle) {
				await folder.removeEntry(name);
			}

			break;
		default: {
			const compare = op[0] === "compareAndSwapText";
			const text = compare || op[0] === "writeText" || op[0] === "overwriteText";

			if (compare && await read(handle, false) !== op[3]) {
				return null;
			}

			if (handle && (op[0] === "writeText" || op[0] === "writeBytes")) {
				throw new DeviceError("exists");
			}

			if (!handle && (await list(folder, token)).length >= MAX_FILES) {
				throw new DeviceError("too_large");
			}

			await write(folder, name, handle, text ? op[2] : decodeBase64(op[2]), token);
			return compare ? "1" : null;
		}
	}

	return null;
}

/** 同じアプリからの操作を順番に実行する。中止した予約は待ち行列から取り除く。 */
export function perform(
	project: string | undefined, op: Request, finish: Finish<string | null>, fail: Fail,
): () => void {
	if (!supported()) {
		throw new DeviceError("unavailable");
	}

	if (active.size >= 64) {
		throw new DeviceError("busy");
	}

	const path = web.location.pathname.replace(/\/index\.html$/, "/");
	const scope = project ? "dev:" + project : "app:" + path;
	const token = new web.AbortController();
	const result = web.navigator.locks.request(
		"ruvo.files.v1:" + scope, { signal: token.signal }, () => run(scope, op, token),
	);

	active.add(token);
	result.finally(() => active.delete(token)).then(finish, (error) => fail(deviceError(error)));
	return () => token.abort();
}

/** ホットリロードで古いモジュールの書き込み待ちを残さない。 */
function cleanup(): void {
	for (const token of active) {
		token.abort();
	}
}
host()?.onDispose?.(cleanup);
