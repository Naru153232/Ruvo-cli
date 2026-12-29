// WebSocket の公開窓口。wss と ws の文字列だけを扱い、接続はブラウザかホストの OS に任せる。
import { byteLength, DeviceError, host, submit } from "ruvo/operation";
import type { Engine } from "ruvo/runtime";

/** 同時に開ける接続の数。ネイティブのホストと揃える。 */
const LIMIT = 4;
/** 一件の文字列の UTF-8 の上限。 */
const MAX_MESSAGE = 512 * 1024;
const ADDRESS = /^wss?:\/\/[A-Za-z0-9.:[\]-]+(?:[/?][!"$-[\]-~]*)?$/;

export type SocketHandlers = {
	onOpen?(): void;
	onMessage?(data: string): void;
	/** 失敗した場合は、続けて onClose も呼ぶ。 */
	onError?(error: DeviceError): void;
	/** 一つの接続につき一度だけ呼ぶ。 */
	onClose?(code: number, reason: string): void;
};

export type SocketConnection = {
	/** 開く前や閉じた後は unavailable を投げる。 */
	send(data: string): void;
	/** code は 1000 か 3000 から 4999。結果は onClose で知らせる。 */
	close(code?: number): void;
};

export type SocketService = {
	isAvailable(): boolean;
	connect(url: string, handlers?: SocketHandlers): SocketConnection;
};

type Browser = {
	send(data: string): void;
	close(code?: number): void;
	onopen: (() => void) | null;
	onmessage: ((event: { data: unknown }) => void) | null;
	onerror: (() => void) | null;
	onclose: ((event: { code: number; reason: string }) => void) | null;
};
type BrowserType = new (url: string) => Browser;

/** 接続の終了処理。画面を差し替えるときは、知らせずに閉じる。 */
const active = new Set<() => void>();
let lastId = 0;

/** ブラウザの WebSocket を調べる。型検査はネイティブと共用するので、ここで型を書く。 */
function browser(): BrowserType | undefined {
	return (globalThis as unknown as { WebSocket?: BrowserType }).WebSocket;
}

/** ホストの申告だけを調べ、接続を始めない。 */
function available(): boolean {
	try {
		const info = host()?.hostInfo;

		return info?.name === "web" ? typeof browser() === "function" : info?.websocket === true;
	} catch {
		return false;
	}
}

/** 文字列の形と大きさを確かめる。 */
function checkMessage(data: unknown): asserts data is string {
	if (typeof data !== "string") {
		throw new DeviceError("invalid");
	}

	if (byteLength(data, MAX_MESSAGE) > MAX_MESSAGE) {
		throw new DeviceError("too_large");
	}
}

/** 利用者が指定できる終了の番号だけを通す。 */
function checkCode(code: number): void {
	if (code !== 1000 && !(Number.isInteger(code) && code >= 3000 && code <= 4999)) {
		throw new DeviceError("invalid");
	}
}

/** 知らせる側の例外で、受信を止めない。 */
function notify(handler: () => void): void {
	try {
		handler();
	} catch (error) {
		Promise.resolve().then(() => { throw error; });
	}
}

/** ブラウザの接続。文字列以外と大きすぎる受信は失敗にする。 */
function web(url: string, handlers: SocketHandlers): SocketConnection {
	const Type = browser()!;
	const socket = new Type(url);
	let open = false;
	let done = false;

	/** 知らせずに閉じる。 */
	function dispose(): void {
		done = true;
		active.delete(dispose);
		socket.close(1000);
	}

	/** 終了を一度だけ知らせる。 */
	function finish(code: number, reason: string): void {
		if (done) {
			return;
		}

		done = true;
		open = false;
		active.delete(dispose);
		notify(() => handlers.onClose?.(code, reason));
	}

	active.add(dispose);
	socket.onopen = () => {
		if (!done) {
			open = true;
			notify(() => handlers.onOpen?.());
		}
	};
	socket.onmessage = ({ data }) => {
		if (done) {
			return;
		}

		try {
			checkMessage(data);
		} catch (error) {
			notify(() => handlers.onError?.(error as DeviceError));
			socket.close(1000);
			return;
		}

		notify(() => handlers.onMessage?.(data));
	};
	socket.onerror = () => {
		if (!done) {
			notify(() => handlers.onError?.(new DeviceError("io")));
		}
	};
	socket.onclose = ({ code, reason }) => finish(code, reason);

	return {
		send(data) {
			checkMessage(data);

			if (!open || done) {
				throw new DeviceError("unavailable");
			}

			socket.send(data);
		},
		close(code = 1000) {
			checkCode(code);
			open = false;

			if (!done) {
				socket.close(code);
			}
		},
	};
}

/** ホストの接続。受信は一件ずつ依頼し、閉じた知らせが届くまで続ける。 */
function native(engine: Engine, url: string, handlers: SocketHandlers): SocketConnection {
	const id = String(++lastId);
	let open = false;
	let done = false;
	let closing = false;

	/** 一件の依頼を送る。結果の文字列は finish に渡す。 */
	function request(
		args: string[], finish: (value: string | null) => void, fail: (error: DeviceError) => void,
	): void {
		submit(engine, "service", ["socket", args[0], id, ...args.slice(1)], { finish, fail });
	}

	/** 終わった接続の枠を空ける。 */
	function release(): void {
		done = true;
		open = false;
		active.delete(dispose);
	}

	/** 知らせずに閉じる。 */
	function dispose(): void {
		release();

		try {
			request(["close", "1000"], () => {}, () => {});
		} catch {
			// 画面が終わる途中なら、ホストが受信のない接続を閉じる。
		}
	}

	/** 失敗と終了を知らせる。 */
	function broken(error: DeviceError): void {
		if (done) {
			return;
		}

		dispose();

		// 画面の差し替えによる中止は知らせない。
		if (error.code !== "cancelled") {
			notify(() => handlers.onError?.(error));
			notify(() => handlers.onClose?.(1006, ""));
		}
	}

	/** 次の出来事を一件待つ。 */
	function receive(): void {
		if (done) {
			return;
		}

		try {
			request(["receive"], handle, broken);
		} catch (error) {
			broken(error as DeviceError);
		}
	}

	/** ホストが返した出来事を、呼び出し元に知らせる。 */
	function handle(value: string | null): void {
		if (done) {
			return;
		}

		let event: { type?: unknown; data?: unknown; code?: unknown; reason?: unknown };

		try {
			event = JSON.parse(value ?? "null") ?? {};
		} catch {
			return broken(new DeviceError("io"));
		}

		if (event.type === "close") {
			release();
			notify(() => handlers.onClose?.(Number(event.code), String(event.reason ?? "")));
			return;
		}

		if (event.type === "open") {
			if (!closing) {
				open = true;
				notify(() => handlers.onOpen?.());
			}
		} else if (event.type === "message" && typeof event.data === "string") {
			const data = event.data;

			if (!closing) {
				notify(() => handlers.onMessage?.(data));
			}
		} else if (event.type === "error") {
			notify(() => handlers.onError?.(new DeviceError("io")));
		} else {
			return broken(new DeviceError("io"));
		}

		receive();
	}

	active.add(dispose);

	try {
		request(["open", url], () => {}, broken);
		receive();
	} catch (error) {
		release();
		throw error;
	}

	return {
		send(data) {
			checkMessage(data);

			if (!open || done) {
				throw new DeviceError("unavailable");
			}

			request(["send", data], () => {}, (error) => {
				if (!done && error.code !== "cancelled") {
					notify(() => handlers.onError?.(error));
				}
			});
		},
		close(code = 1000) {
			checkCode(code);

			if (done || closing) {
				return;
			}

			closing = true;
			open = false;
			request(["close", String(code)], () => {}, broken);
		},
	};
}

/** 宛先を確かめて接続を始める。開いたことは onOpen で知らせる。 */
function connect(url: string, handlers: SocketHandlers = {}): SocketConnection {
	if (typeof url !== "string" || !ADDRESS.test(url)) {
		throw new DeviceError("invalid");
	}

	if (url.length > 8 * 1024) {
		throw new DeviceError("too_large");
	}

	if (!available()) {
		throw new DeviceError("unavailable");
	}

	if (active.size >= LIMIT) {
		throw new DeviceError("busy");
	}

	const engine = host()!;

	return engine.hostInfo?.name === "web" ? web(url, handlers) : native(engine, url, handlers);
}

/** 開発中のモジュール差し替えで、古い画面の接続を残さない。 */
function cleanup(): void {
	for (const dispose of [...active]) {
		dispose();
	}
}
host()?.onDispose?.(cleanup);

export const Socket: SocketService = { isAvailable: available, connect };
