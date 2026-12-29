// ブラウザの fetch で一度だけ送る。上限を超えた応答は途中で読むのをやめる。
import { DeviceError, deviceError } from "ruvo/operation";
import type { Fail, Finish } from "ruvo/operation";
import { MAX_RESPONSE, response } from "ruvo/network-data";
import type { NetworkResponse, Prepared } from "ruvo/network-data";

// ネイティブアプリの型検査にも使うため、ここで必要なブラウザの型だけを書く。
type Reader = { read(): Promise<{ done: boolean; value?: Uint8Array }> };
type Answer = {
	status: number;
	headers: { forEach(visit: (value: string, name: string) => void): void };
	body: { getReader(): Reader } | null;
};
type Browser = {
	fetch(url: string, options: Record<string, unknown>): Promise<Answer>;
	AbortController: new () => { signal: unknown; abort(): void };
	TextDecoder: new (name: "utf-8", options: { fatal: true }) => {
		decode(bytes: Uint8Array): string;
	};
};
const web = globalThis as unknown as Browser;

/** 送信、中止、文字の変換がそろっているかを調べる。 */
export function supportsFetch(): boolean {
	return typeof web.fetch === "function" && typeof web.AbortController === "function"
		&& typeof web.TextDecoder === "function";
}

/** 申告された大きさを信用せず、届いた量で打ち切る。 */
async function read(answer: Answer): Promise<string> {
	const reader = answer.body?.getReader();
	const chunks: Uint8Array[] = [];
	let size = 0;

	while (reader) {
		const { done, value } = await reader.read();

		if (done || !value) {
			break;
		}

		size += value.length;

		if (size > MAX_RESPONSE) {
			throw new DeviceError("too_large");
		}

		chunks.push(value);
	}

	const bytes = new Uint8Array(size);
	let offset = 0;

	for (const chunk of chunks) {
		bytes.set(chunk, offset);
		offset += chunk.length;
	}

	try {
		return new web.TextDecoder("utf-8", { fatal: true }).decode(bytes);
	} catch {
		throw new DeviceError("corrupt");
	}
}

/** Cookie、参照元、キャッシュを使わない。転送は認証用の値を別の宛先に渡しうるため拒否する。 */
async function exchange(request: Prepared, signal: unknown): Promise<NetworkResponse> {
	const { url, method, headers, body } = request;
	const answer = await web.fetch(url, {
		method, headers, signal, cache: "no-store", credentials: "omit",
		redirect: "error", referrerPolicy: "no-referrer",
		...(body === null ? {} : { body }),
	});
	const received: Record<string, string> = {};

	answer.headers.forEach((value, name) => { received[name] = value; });
	return response({ status: answer.status, headers: received, body: await read(answer) });
}

/** 失敗と中止のどちらでも、残りの受信を止める。 */
export function send(
	request: Prepared, finish: Finish<NetworkResponse>, fail: Fail,
): () => void {
	const controller = new web.AbortController();

	exchange(request, controller.signal).then(finish, (error: unknown) => {
		controller.abort();
		fail(deviceError(error));
	});
	return () => controller.abort();
}
