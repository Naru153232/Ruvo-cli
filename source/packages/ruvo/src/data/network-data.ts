// 通信の依頼と応答を、環境によらず同じ上限と規則で検査する。
import { DeviceError, byteLength } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

export type NetworkMethod = "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE";

export type NetworkOptions = Readonly<{
	/** 省略時は GET。 */
	method?: NetworkMethod;
	/** 接続の管理に使う名前と Cookie は指定できない。 */
	headers?: Readonly<Record<string, string>>;
	/** UTF-8 で 1 MiB まで。GET と HEAD には指定できない。 */
	body?: string;
	/** 応答を読み終えるまでの上限。1 から 120,000 ミリ秒で、省略時は 30,000。 */
	timeout?: number;
}>;

export type NetworkResponse = Readonly<{
	/** HTTP の状態。400 以上でも失敗にはしない。 */
	status: number;
	/** 200 から 299 なら true。 */
	ok: boolean;
	/** 小文字の名前で引く。Web ではサーバーが公開したヘッダーだけが届く。 */
	headers: Readonly<Record<string, string | undefined>>;
	/** UTF-8 の本文。4 MiB まで。 */
	body: string;
	/** 本文を JSON として読む。形式が違えば corrupt。値の型は呼び出し側で確かめる。 */
	json(): unknown;
}>;

export interface NetworkService {
	/** 通信を始めず、ホストの対応だけを調べる。接続できることは保証しない。 */
	isAvailable(): boolean;
	/** https の宛先に一度だけ送る。http には `allowHttp` を設定したアプリだけが送れる。Cookie を送らず、転送をたどらない。 */
	request(url: string, options?: NetworkOptions): DeviceTask<NetworkResponse>;
}

/** 検査を終え、既定値を補った依頼。 */
export type Prepared = {
	method: NetworkMethod;
	url: string;
	headers: Record<string, string>;
	body: string | null;
	timeout: number;
};

export const MAX_RESPONSE = 4 * 1024 * 1024;
const MAX_REQUEST = 1024 * 1024;
const METHODS = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
const ADDRESS = /^https?:\/\/[A-Za-z0-9.:[\]-]+(?:[/?][!"$-[\]-~]*)?$/;
const RESERVED = new Set([
	"accept-charset", "accept-encoding", "connection", "content-length", "cookie", "cookie2",
	"date", "dnt", "expect", "host", "keep-alive", "origin", "permissions-policy", "referer",
	"set-cookie", "te", "trailer", "transfer-encoding", "upgrade", "via",
]);

/** https と http を許す。http を使えるかは Engine が決める。利用者情報、断片、エスケープしていない文字は受け付けない。 */
function checkAddress(url: unknown): asserts url is string {
	if (typeof url !== "string") {
		throw new DeviceError("invalid");
	}

	if (url.length > 8192) {
		throw new DeviceError("too_large");
	}

	if (!ADDRESS.test(url)) {
		throw new DeviceError("invalid");
	}
}

/** 名前を小文字にそろえ、重複と行の区切りの混入を拒否する。 */
function prepareHeaders(source: unknown): Record<string, string> {
	const headers: Record<string, string> = Object.create(null);

	if (source === undefined) {
		return headers;
	}

	if (!source || typeof source !== "object" || Array.isArray(source)) {
		throw new DeviceError("invalid");
	}

	const items = Object.entries(source);
	let size = 0;

	for (const [key, value] of items) {
		const name = key.toLowerCase();

		if (!/^[a-z0-9!#$%&'*+.^_`|~-]+$/.test(name) || RESERVED.has(name) || name in headers
			|| /^(?:access-control|proxy|sec)-/.test(name) || typeof value !== "string"
			|| value.trim() !== value || !/^[\t\x20-\x7e]*$/.test(value)) {
			throw new DeviceError("invalid");
		}

		headers[name] = value;
		size += name.length + value.length;
	}

	if (items.length > 64 || size > 16_384) {
		throw new DeviceError("too_large");
	}

	return headers;
}

/** 送る前にすべての引数を確かめる。誤りの内容をエラー文に含めない。 */
export function prepare(url: unknown, options: unknown = {}): Prepared {
	if (!options || typeof options !== "object") {
		throw new DeviceError("invalid");
	}

	const {
		method = "GET", headers: given, body = null, timeout = 30_000,
	} = options as Record<string, unknown>;

	checkAddress(url);

	if (typeof method !== "string" || !METHODS.includes(method)
		|| typeof timeout !== "number" || !Number.isInteger(timeout)
		|| timeout < 1 || timeout > 120_000
		|| (body !== null && (typeof body !== "string" || method === "GET" || method === "HEAD"))) {
		throw new DeviceError("invalid");
	}

	const headers = prepareHeaders(given);

	if (body !== null) {
		if (byteLength(body as string, MAX_REQUEST) > MAX_REQUEST) {
			throw new DeviceError("too_large");
		}

		// ブラウザが補う値に、ほかの環境もそろえる。
		headers["content-type"] ??= "text/plain;charset=UTF-8";
	}

	return { method: method as NetworkMethod, url, headers, body: body as string | null, timeout };
}

/** ホストや代役が返した値を検査し、変更できない応答にまとめる。 */
export function response(value: unknown): NetworkResponse {
	const { status, headers: given, body } = (value ?? {}) as Record<string, unknown>;

	if (typeof status !== "number" || !Number.isInteger(status) || status < 200 || status > 599
		|| typeof body !== "string" || !given || typeof given !== "object") {
		throw new DeviceError("io");
	}

	const headers: Record<string, string> = Object.create(null);

	for (const [name, item] of Object.entries(given)) {
		if (typeof item !== "string") {
			throw new DeviceError("io");
		}

		headers[name.toLowerCase()] = item;
	}

	/** 読めない本文の内容を、エラー文に残さない。 */
	function json(): unknown {
		try {
			return JSON.parse(body as string);
		} catch {
			throw new DeviceError("corrupt");
		}
	}
	return Object.freeze({
		status, ok: status < 300, headers: Object.freeze(headers), body, json,
	});
}
