// ファイルの共通規則。表示名はパスとして解釈せず、大小文字や Unicode の形を保つ。
import { byteLength, DeviceError } from "ruvo/operation";

export const MAX_FILES = 128;
export const MAX_NAME = 96;
export const MAX_TEXT = 256 * 1024;
export const MAX_BYTES = 4 * 1024 * 1024;
const DIGITS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

export type Request = ["listFiles"] | ["readText", string] | ["removeFile", string]
	| ["writeText" | "overwriteText", string, string]
	| ["compareAndSwapText", string, string, string | null]
	| ["readBytes", string] | ["writeBytes" | "overwriteBytes", string, string];
export type WriteOptions = { overwrite?: boolean };

/** すべての保存先に対して一階層の名前と UTF-8 のバイト上限を適用する。 */
export function validateName(name: string): void {
	if (typeof name !== "string" || !name || name.trim() !== name || name.startsWith(".")
		|| /[\\\/:\u0000-\u001f\u007f-\u009f]/.test(name)) {
		throw new DeviceError("invalid");
	}

	if (byteLength(name, MAX_NAME) > MAX_NAME) {
		throw new DeviceError("too_large");
	}
}

/** 文字列以外の本文は変換せず、名前と本文の両方を保存前に検査する。 */
export function validate(op: Request): void {
	if (op[0] === "listFiles") {
		return;
	}

	validateName(op[1]);

	if (op[0] === "writeBytes" || op[0] === "overwriteBytes") {
		if (typeof op[2] !== "string") {
			throw new DeviceError("invalid");
		}

		if (op[2].length > Math.ceil(MAX_BYTES / 3) * 4) {
			throw new DeviceError("too_large");
		}

		return;
	}

	if (op[0] !== "writeText" && op[0] !== "overwriteText" && op[0] !== "compareAndSwapText") {
		return;
	}

	validateText(op[2]);

	if (op[0] === "compareAndSwapText" && op[3] !== null) {
		validateText(op[3]);
	}
}

/** 比較元も書き込む本文と同じ上限で受け取る。 */
function validateText(text: string): void {
	if (typeof text !== "string") {
		throw new DeviceError("invalid");
	}

	if (byteLength(text, MAX_TEXT) > MAX_TEXT) {
		throw new DeviceError("too_large");
	}
}

/** 呼び出し時の許可を固定する。後から同じオブジェクトを書き換えても上書きを許さない。 */
export function writeMethod(options?: WriteOptions): "writeText" | "overwriteText" | null {
	if (options === undefined) {
		return "writeText";
	}

	try {
		if (!options || typeof options !== "object" || Array.isArray(options)) {
			return null;
		}

		const value = Object.prototype.hasOwnProperty.call(options, "overwrite")
			? options.overwrite : undefined;

		if (value !== undefined && typeof value !== "boolean") {
			return null;
		}

		return value ? "overwriteText" : "writeText";
	} catch {
		return null;
	}
}

/** 不正な一覧や重複があれば、部分的な内容を表示せずに失敗を伝える。 */
export function names(text: string | null): string[] {
	try {
		const result: unknown = text === null ? null : JSON.parse(text);

		if (
			!Array.isArray(result) ||
			result.length > MAX_FILES ||
			new Set(result).size !== result.length
		) {
			throw new DeviceError("corrupt");
		}

		for (const name of result) {
			validateName(name);
		}

		return result.sort();
	} catch {
		throw new DeviceError("corrupt");
	}
}

/** 本文の読み込みと条件付き保存の比較で、同じ上限と UTF-8 の検査を使う。 */
function readMemoryText(content: string | undefined): string | null {
	if (content === undefined) {
		return null;
	}

	if (content.length > Math.ceil(MAX_TEXT / 3) * 4) {
		throw new DeviceError("corrupt");
	}

	const bytes = decodeBase64(content);

	if (bytes.length > MAX_TEXT) {
		throw new DeviceError("corrupt");
	}

	return utf8Text(bytes);
}

/** 実際の保存先がなくても同じ上限で読み書きや失敗を試せるようにする。内容は Base64 で持つ。 */
export function memory(data: Map<string, string>, op: Request): string | null {
	if (op[0] === "listFiles") {
		return JSON.stringify([...data.keys()]);
	}

	const name = op[1];

	if (op[0] === "readText") {
		return readMemoryText(data.get(name));
	}

	if (op[0] === "readBytes") {
		return data.get(name) ?? null;
	}

	if (op[0] === "removeFile") {
		data.delete(name);
	} else {
		if (op[0] === "compareAndSwapText" && readMemoryText(data.get(name)) !== op[3]) {
			return null;
		}

		if (data.has(name)) {
			if (op[0] === "writeText" || op[0] === "writeBytes") {
				throw new DeviceError("exists");
			}
		} else if (data.size >= MAX_FILES) {
			throw new DeviceError("too_large");
		}

		const text = op[0] === "writeText" || op[0] === "overwriteText" || op[0] === "compareAndSwapText";

		data.set(name, text ? encodeBase64(utf8Bytes(op[2])) : op[2]);
	}

	return op[0] === "compareAndSwapText" ? "1" : null;
}

/** 途中の文字列を一文字ずつ連結せず、4096 文字ずつまとめて確定する。 */
export function encodeBase64(bytes: Uint8Array): string {
	const parts: string[] = [];
	const chunk: string[] = [];

	for (let i = 0; i < bytes.length; i += 3) {
		const value = (bytes[i]! << 16) | ((bytes[i + 1] ?? 0) << 8) | (bytes[i + 2] ?? 0);

		chunk.push(
			DIGITS[value >> 18]!,
			DIGITS[(value >> 12) & 63]!,
			i + 1 < bytes.length ? DIGITS[(value >> 6) & 63]! : "=",
			i + 2 < bytes.length ? DIGITS[value & 63]! : "=",
		);

		if (chunk.length === 4096) {
			parts.push(chunk.join(""));
			chunk.length = 0;
		}
	}

	if (chunk.length) {
		parts.push(chunk.join(""));
	}

	return parts.join("");
}

/** ホストやこの実装が作った Base64 を読む。形式が違えば corrupt。 */
export function decodeBase64(text: string): Uint8Array {
	if (text.length % 4 !== 0) {
		throw new DeviceError("corrupt");
	}

	const padding = text.endsWith("==") ? 2 : text.endsWith("=") ? 1 : 0;
	const bytes = new Uint8Array((text.length / 4) * 3 - padding);
	let value = 0;
	let bits = 0;
	let position = 0;

	// 正規表現の直前の入力にファイル全体を残さず、復号と一緒に文字を検査する。
	for (let i = 0; i < text.length - padding; i++) {
		const digit = DIGITS.indexOf(text[i]!);

		if (digit < 0) {
			throw new DeviceError("corrupt");
		}

		value = ((value << 6) | digit) & 0xffffff;
		bits += 6;

		if (bits >= 8) {
			bits -= 8;
			bytes[position++] = (value >> bits) & 255;
		}
	}

	return bytes;
}

/** 孤立したサロゲートは encodeURIComponent が拒否する。 */
export function utf8Bytes(text: string): Uint8Array {
	const binary = encodeURIComponent(text).replace(/%([0-9A-F]{2})/g,
		(_, hex: string) => String.fromCharCode(parseInt(hex, 16)));

	return Uint8Array.from(binary, (character) => character.charCodeAt(0));
}

/** 不正な UTF-8 は置換せず、失敗にする。 */
export function utf8Text(bytes: Uint8Array): string {
	let escaped = "";

	for (const byte of bytes) {
		escaped += "%" + byte.toString(16).padStart(2, "0");
	}

	try {
		return decodeURIComponent(escaped);
	} catch {
		throw new DeviceError("corrupt");
	}
}
