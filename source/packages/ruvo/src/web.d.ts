// アプリのコードで使える、ブラウザ標準の機能の型。clock-app.d.ts から読み込む。
//
// tsconfig.json の lib に DOM を加えた場合と、@types/node を入れた場合は、そちらの型を使う。
// 中身は crates/ruvo-compiler/src/node/web にある。

/** DOM か Node.js の型があれば、同じ名前の型に何も足さない。 */
type RuvoShape<Value> = typeof globalThis extends { onmessage: any } | { __dirname: string } ? {} : Value;

type RuvoHeadersInit = Headers | Iterable<[string, string]> | Record<string, string>;
type RuvoBodyInit = string | ArrayBuffer | ArrayBufferView | Blob | FormData | URLSearchParams | ReadableStream;

/** DOM の型だけが同じ名前を用意しているもの。 */
type RuvoOnlyShape<Value> = typeof globalThis extends { onmessage: any } ? {} : Value;

interface RuvoTextEncoder {
	readonly encoding: string;
	encode(text?: string): Uint8Array<ArrayBuffer>;
	encodeInto(text: string, target: Uint8Array): { read: number; written: number };
}
interface RuvoTextDecoder {
	readonly encoding: string;
	readonly fatal: boolean;
	readonly ignoreBOM: boolean;
	decode(bytes?: ArrayBuffer | ArrayBufferView, options?: { stream?: boolean }): string;
}
interface RuvoURLSearchParams extends Iterable<[string, string]> {
	readonly size: number;
	append(name: string, value: string): void;
	delete(name: string, value?: string): void;
	get(name: string): string | null;
	getAll(name: string): string[];
	has(name: string, value?: string): boolean;
	set(name: string, value: string): void;
	sort(): void;
	forEach(callback: (value: string, name: string) => void): void;
	keys(): IterableIterator<string>;
	values(): IterableIterator<string>;
	entries(): IterableIterator<[string, string]>;
	toString(): string;
}
interface RuvoURL {
	href: string;
	readonly origin: string;
	protocol: string;
	username: string;
	password: string;
	host: string;
	hostname: string;
	port: string;
	pathname: string;
	search: string;
	readonly searchParams: URLSearchParams;
	hash: string;
	toString(): string;
	toJSON(): string;
}
interface RuvoEvent {
	readonly type: string;
	readonly target: EventTarget | null;
	readonly cancelable: boolean;
	readonly defaultPrevented: boolean;
	preventDefault(): void;
	stopImmediatePropagation(): void;
}
interface RuvoEventTarget {
	addEventListener(
		type: string,
		listener: ((event: any) => void) | null,
		options?: boolean | { once?: boolean; signal?: AbortSignal },
	): void;
	removeEventListener(type: string, listener: ((event: any) => void) | null): void;
	dispatchEvent(event: Event): boolean;
}
interface RuvoAbortSignal extends RuvoEventTarget {
	readonly aborted: boolean;
	readonly reason: any;
	onabort: ((event: any) => any) | null;
	throwIfAborted(): void;
}
interface RuvoAbortController {
	readonly signal: AbortSignal;
	abort(reason?: unknown): void;
}
interface RuvoDOMException extends Error {
	readonly code: number;
}
interface RuvoBlob {
	readonly size: number;
	readonly type: string;
	arrayBuffer(): Promise<ArrayBuffer>;
	bytes(): Promise<Uint8Array<ArrayBuffer>>;
	slice(start?: number, end?: number, type?: string): Blob;
	stream(): ReadableStream<Uint8Array<ArrayBuffer>>;
	text(): Promise<string>;
}
interface RuvoFile extends RuvoBlob {
	readonly name: string;
	readonly lastModified: number;
}
interface RuvoFormData extends Iterable<[string, File | string]> {
	append(name: string, value: string | Blob, filename?: string): void;
	set(name: string, value: string | Blob, filename?: string): void;
	delete(name: string): void;
	get(name: string): File | string | null;
	getAll(name: string): (File | string)[];
	has(name: string): boolean;
	forEach(callback: (value: File | string, name: string) => void): void;
}
interface RuvoHeaders extends Iterable<[string, string]> {
	append(name: string, value: string): void;
	set(name: string, value: string): void;
	get(name: string): string | null;
	has(name: string): boolean;
	delete(name: string): void;
	forEach(callback: (value: string, name: string) => void): void;
	keys(): IterableIterator<string>;
	values(): IterableIterator<string>;
	entries(): IterableIterator<[string, string]>;
}
interface RuvoReadableStream<Chunk> extends AsyncIterable<Chunk> {
	readonly locked: boolean;
	cancel(reason?: unknown): Promise<void>;
	getReader(): {
		readonly closed: Promise<unknown>;
		read(): Promise<{ done: false; value: Chunk } | { done: true; value: undefined }>;
		cancel(reason?: unknown): Promise<void>;
		releaseLock(): void;
	};
	tee(): [ReadableStream<Chunk>, ReadableStream<Chunk>];
}
interface RuvoBody {
	readonly body: ReadableStream<Uint8Array<ArrayBuffer>> | null;
	readonly bodyUsed: boolean;
	arrayBuffer(): Promise<ArrayBuffer>;
	blob(): Promise<Blob>;
	bytes(): Promise<Uint8Array<ArrayBuffer>>;
	formData(): Promise<FormData>;
	json(): Promise<any>;
	text(): Promise<string>;
}
interface RuvoRequest extends RuvoBody {
	readonly method: string;
	readonly url: string;
	readonly headers: Headers;
	readonly redirect: "follow" | "error" | "manual";
	readonly signal: AbortSignal;
	clone(): Request;
}
interface RuvoResponse extends RuvoBody {
	readonly ok: boolean;
	readonly status: number;
	readonly statusText: string;
	readonly headers: Headers;
	readonly redirected: boolean;
	readonly type: string;
	readonly url: string;
	clone(): Response;
}
interface RuvoRequestInit {
	method?: string;
	headers?: RuvoHeadersInit;
	body?: RuvoBodyInit | null;
	redirect?: "follow" | "error" | "manual";
	signal?: AbortSignal | null;
}
interface RuvoResponseInit {
	status?: number;
	statusText?: string;
	headers?: RuvoHeadersInit;
}
interface RuvoCrypto {
	/** 渡した配列を、推測できない乱数で埋める。 */
	getRandomValues<Values extends ArrayBufferView>(values: Values): Values;
	randomUUID(): `${string}-${string}-${string}-${string}-${string}`;
	/** SHA の要約、HMAC、PBKDF2 と HKDF だけに対応する。 */
	readonly subtle: any;
}

interface TextEncoder extends RuvoOnlyShape<RuvoTextEncoder> {}
interface TextDecoder extends RuvoOnlyShape<RuvoTextDecoder> {}
interface URL extends RuvoShape<RuvoURL> {}
interface URLSearchParams extends RuvoShape<RuvoURLSearchParams> {}
interface Event extends RuvoShape<RuvoEvent> {}
interface EventTarget extends RuvoShape<RuvoEventTarget> {}
interface AbortSignal extends RuvoShape<RuvoAbortSignal> {}
interface AbortController extends RuvoShape<RuvoAbortController> {}
interface DOMException extends RuvoShape<RuvoDOMException> {}
interface Blob extends RuvoShape<RuvoBlob> {}
interface File extends RuvoShape<RuvoFile> {}
interface FormData extends RuvoShape<RuvoFormData> {}
interface Headers extends RuvoShape<RuvoHeaders> {}
interface ReadableStream<R = any> extends RuvoShape<RuvoReadableStream<R>> {}
interface Request extends RuvoShape<RuvoRequest> {}
interface Response extends RuvoShape<RuvoResponse> {}
interface RequestInit extends RuvoShape<RuvoRequestInit> {}
interface ResponseInit extends RuvoShape<RuvoResponseInit> {}
interface Crypto extends RuvoOnlyShape<RuvoCrypto> {}

declare var TextEncoder: typeof globalThis extends { onmessage: any; TextEncoder: infer Known }
	? Known
	: {
		prototype: TextEncoder;
		new (): TextEncoder;
	};
declare var TextDecoder: typeof globalThis extends { onmessage: any; TextDecoder: infer Known }
	? Known
	: {
		prototype: TextDecoder;
		new (label?: string, options?: { fatal?: boolean; ignoreBOM?: boolean }): TextDecoder;
	};
declare var URL: typeof globalThis extends { onmessage: any; URL: infer Known }
	? Known
	: {
		prototype: URL;
		new (url: string | URL, base?: string | URL): URL;
		canParse(url: string | URL, base?: string | URL): boolean;
		parse(url: string | URL, base?: string | URL): URL | null;
	};
declare var URLSearchParams: typeof globalThis extends { onmessage: any; URLSearchParams: infer Known }
	? Known
	: {
		prototype: URLSearchParams;
		new (init?: string | URLSearchParams | Iterable<[string, string]> | Record<string, string>): URLSearchParams;
	};
declare var Event: typeof globalThis extends { onmessage: any; Event: infer Known }
	? Known
	: {
		prototype: Event;
		new (type: string, options?: { cancelable?: boolean }): Event;
	};
declare var EventTarget: typeof globalThis extends { onmessage: any; EventTarget: infer Known }
	? Known
	: {
		prototype: EventTarget;
		new (): EventTarget;
	};
declare var AbortSignal: typeof globalThis extends { onmessage: any; AbortSignal: infer Known }
	? Known
	: {
		prototype: AbortSignal;
		abort(reason?: unknown): AbortSignal;
		any(signals: Iterable<AbortSignal>): AbortSignal;
		timeout(milliseconds: number): AbortSignal;
	};
declare var AbortController: typeof globalThis extends { onmessage: any; AbortController: infer Known }
	? Known
	: {
		prototype: AbortController;
		new (): AbortController;
	};
declare var DOMException: typeof globalThis extends { onmessage: any; DOMException: infer Known }
	? Known
	: {
		prototype: DOMException;
		new (message?: string, name?: string): DOMException;
	};
declare var Blob: typeof globalThis extends { onmessage: any; Blob: infer Known }
	? Known
	: {
		prototype: Blob;
		new (parts?: Iterable<string | ArrayBuffer | ArrayBufferView | Blob>, options?: { type?: string }): Blob;
	};
declare var File: typeof globalThis extends { onmessage: any; File: infer Known }
	? Known
	: {
		prototype: File;
		new (
			parts: Iterable<string | ArrayBuffer | ArrayBufferView | Blob>,
			name: string,
			options?: { type?: string; lastModified?: number },
		): File;
	};
declare var FormData: typeof globalThis extends { onmessage: any; FormData: infer Known }
	? Known
	: {
		prototype: FormData;
		new (): FormData;
	};
declare var Headers: typeof globalThis extends { onmessage: any; Headers: infer Known }
	? Known
	: {
		prototype: Headers;
		new (init?: RuvoHeadersInit): Headers;
	};
declare var ReadableStream: typeof globalThis extends { onmessage: any; ReadableStream: infer Known }
	? Known
	: {
		prototype: ReadableStream;
		new <R = any>(source?: {
			start?(controller: any): unknown;
			pull?(controller: any): unknown;
			cancel?(reason?: unknown): unknown;
		}): ReadableStream<R>;
	};
declare var Request: typeof globalThis extends { onmessage: any; Request: infer Known }
	? Known
	: {
		prototype: Request;
		new (input: string | URL | Request, init?: RequestInit): Request;
	};
declare var Response: typeof globalThis extends { onmessage: any; Response: infer Known }
	? Known
	: {
		prototype: Response;
		new (body?: RuvoBodyInit | null, init?: ResponseInit): Response;
		json(value: unknown, init?: ResponseInit): Response;
	};
declare var crypto: typeof globalThis extends { onmessage: any; crypto: infer Known }
	? Known
	: Crypto;

/** `https` の宛先と通信する。使うファイルにだけ、必要な処理を同梱する。 */
declare function fetch(input: string | URL | Request, init?: RequestInit): Promise<Response>;
/** 一文字を一バイトとみなし、Base64 にする。 */
declare function btoa(text: string): string;
/** Base64 を、一文字が一バイトの文字列に戻す。 */
declare function atob(data: string): string;
/** 値を、中の配列やオブジェクトまで複製する。関数は複製できない。 */
declare function structuredClone<T>(value: T, options?: { transfer?: any[] }): T;
