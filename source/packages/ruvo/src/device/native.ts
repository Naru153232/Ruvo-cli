// OS 固有の機能と、アプリ自身のネイティブコードを呼ぶ共通の窓口。各機能のモジュールはこれを型付きで包む。
import { onAppEvent } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type { Component } from "ruvo/jsx-runtime";
import { DeviceError, byteLength, host, submit, task } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { prompt } from "ruvo/prompt";
import { useEffect, useState } from "ruvo/state";

/** 引数の JSON の上限。Engine の NATIVE_ARGS_BYTES と合わせる。 */
const MAX_ARGS = 64 * 1024;
/** ファイルの中身を渡す手続きの上限。Engine の NativeCall::args_limit と合わせる。 */
const MAX_CONTENT = Math.ceil(8 * 1024 * 1024 / 3) * 4 + 1024;

/** 中身を base64 で渡すので、上限を広げる手続き。 */
const CONTENT_CALLS: readonly string[] = ["photos.save", "pdf.store", "quickLook.open"];
/** 画面に重ねる部品の値の上限。Engine の描画のたびに写すので、際限なく大きくしない。 */
const MAX_VIEW = 1024 * 1024;

/** ホストが知らせる、使える機能の名前。 */
export type NativeModuleName =
	| "contacts" | "calendar" | "photos" | "motion" | "liveActivities" | "purchases" | "review"
	| "system" | "background" | "push" | "tabBar" | "toolbar" | "symbol"
	| "webView" | "map" | "pdf" | "quickLook" | "appleSignIn"
	| "widgetActions" | "windows" | "mac";

/** 続けて届く値。module と name で種類を見分ける。 */
export type NativeEvent<T = unknown> = { module: NativeModuleName; name: string; data: T };

/** この端末とアプリで、その機能を使えるか。Web では使えない。開発用アプリには、OS への申告がいらないものだけが入る。 */
export function nativeAvailable(module: NativeModuleName): boolean {
	try {
		return host()?.hostInfo?.native?.includes(module) === true;
	} catch {
		return false;
	}
}

/** 引数を JSON にして大きさを確かめる。 */
function encode(args: unknown, limit: number = MAX_ARGS): string {
	const text = JSON.stringify(args ?? null);

	if (text === undefined) {
		throw new DeviceError("invalid");
	}

	if (byteLength(text, limit) > limit) {
		throw new DeviceError("too_large");
	}

	return text;
}

/** 手続きの引数を JSON にする。ファイルの中身は大きいので、文字数だけを見て、残りの確認は Engine に任せる。 */
function encodeCall(module: NativeModuleName, method: string, args: unknown): string {
	if (!CONTENT_CALLS.includes(`${module}.${method}`)) {
		return encode(args);
	}

	const text = JSON.stringify(args);

	if (text.length > MAX_CONTENT) {
		throw new DeviceError("too_large");
	}

	return text;
}

/** ホストに渡し、返った JSON を読む。 */
function send<T>(
	module: NativeModuleName, method: string, text: string, finish: Finish<T>, fail: Fail,
): () => void {
	const engine = host();

	if (!engine || !nativeAvailable(module)) {
		throw new DeviceError("unavailable");
	}

	return submit(engine, "service", ["native", module, method, text], {
		finish: (value) => {
			try {
				finish((value === null ? null : JSON.parse(value)) as T);
			} catch {
				fail(new DeviceError("corrupt"));
			}
		},
		fail,
	});
}

/** 画面を開かない手続きを呼ぶ。 */
export function callNative<T>(module: NativeModuleName, method: string, args?: unknown): DeviceTask<T> {
	return task<T>((finish, fail) => send(module, method, encodeCall(module, method, args), finish, fail));
}

/** OS の画面を開く手続きを呼ぶ。押下の処理の中で、最初の await より前に呼ぶ。 */
export function promptNative<T>(module: NativeModuleName, method: string, args?: unknown): DeviceTask<T> {
	let text = "";

	return prompt<T>(() => {
		text = encode(args);

		if (!nativeAvailable(module)) {
			throw new DeviceError("unavailable");
		}
	}, (finish, fail) => send(module, method, text, finish, fail));
}

/** 続けて届く値を受け取る。name を省くと、その機能のすべての値。戻り値で解除する。 */
export function onNativeEvent<T = unknown>(
	module: NativeModuleName, name: string | undefined, listener: (data: T, name: string) => void,
): () => void {
	return onAppEvent("native", (event: NativeEvent<T>) => {
		if (event?.module !== module || (name !== undefined && event.name !== name)) {
			return;
		}

		listener(event.data, event.name);
	});
}

/**
 * 起動直後にも届く値を受け取る。ネイティブ側は、ここで登録が済んだと知らせるまで値を持っておく。
 */
export function onHeldEvent<T = unknown>(
	module: NativeModuleName, name: string, listener: (data: T) => void,
): () => void {
	const stop = onNativeEvent<T>(module, name, listener);

	if (nativeAvailable(module)) {
		// 失敗しても、これから届く値は受け取れる。
		callNative(module, "listen", { name }).catch(() => {});
	}

	return stop;
}

/**
 * `completeAction` まで端末に残る出来事を受け取る。受け取り口を足すたびにネイティブ側が
 * 残りを送り直すので、同じ受け取り口には同じ出来事を一度だけ渡し、二重の保存を防ぐ。
 */
export function onStoredEvent<T extends { eventId: string }>(
	module: NativeModuleName, name: string, listener: (event: T) => void,
): () => void {
	const seen = new Set<string>();

	return onHeldEvent<T>(module, name, (event) => {
		if (seen.has(event.eventId)) {
			return;
		}

		seen.add(event.eventId);
		listener(event);
	});
}

/** 日時を、ホストが読むミリ秒にする。 */
export function toMillis(value: Date | number | undefined | null): number | null {
	if (value === undefined || value === null) {
		return null;
	}

	const time = value instanceof Date ? value.getTime() : value;

	if (!Number.isFinite(time)) {
		throw new DeviceError("invalid");
	}

	return time;
}

/** ホストが返したミリ秒を日時にする。 */
export function fromMillis(value: unknown): Date | null {
	return typeof value === "number" ? new Date(value) : null;
}

/** 結果を変換する Promise を、中止できる形のまま返す。 */
export function mapTask<A, B>(source: DeviceTask<A>, map: (value: A) => B): DeviceTask<B> {
	return Object.assign(source.then(map), { cancel: () => source.cancel() });
}

/** アプリのネイティブコードが返したエラー。message は、そのコードが付けた説明。 */
export class NativeCodeError extends Error {
	/** ネイティブ側が付けた説明を、そのまま message にする。 */
	constructor(message: string) {
		super(message);
		this.name = "NativeCodeError";
	}
}

/** アプリのネイティブコードの返事。失敗は説明の文字列で届く。 */
type Outcome = { value?: unknown; error?: string };

/** 返事から値を取り出し、失敗なら例外にする。 */
function unwrap(outcome: Outcome | null): unknown {
	if (typeof outcome?.error === "string") {
		throw new NativeCodeError(outcome.error);
	}

	return outcome?.value;
}

/** コールバックごとに重ならない番号。 */
let lastCallback = 0;

/** アプリのネイティブコードの関数を呼ぶ関数を作る。`./native/名前` の import を変換した結果が使う。 */
export function nativeFunction(
	module: string, method: string,
): (...args: unknown[]) => DeviceTask<unknown> {
	return (...args) => {
		const stops: (() => void)[] = [];
		// 関数の引数は番号にして渡し、ネイティブ側が呼ぶたびに届くイベントで呼び返す。
		const sent = args.map((arg) => {
			if (typeof arg !== "function") {
				return arg;
			}

			const id = ++lastCallback;

			stops.push(onNativeEvent(module as NativeModuleName, `cb${id}`, (value) => arg(value)));
			return { ruvoCallback: id };
		});
		const stop = () => {
			stops.forEach((end) => end());
		};
		const result = mapTask(
			callNative<Outcome | null>(module as NativeModuleName, method, sent), unwrap,
		);

		// コールバックは、呼び出しが終わるまで受け取る。
		result.then(stop, stop);
		return result;
	};
}

/** アプリのネイティブコードが続けて送る値の受け取り口を作る。 */
export function nativeEvents(
	module: string,
): <T = any>(name: string, listener: (data: T) => void) => () => void {
	return (name, listener) => onNativeEvent(module as NativeModuleName, name, (data) => {
		listener(data as never);
	});
}

/** 表示ごとに重ならない番号。ネイティブ側のイベントがどの表示のものかを見分ける。 */
let lastView = 0;

/** `change` の受け取り口の名前は `onChange`。 */
function handlerName(event: string): string {
	return `on${event.charAt(0).toUpperCase()}${event.slice(1)}`;
}

/** props を、渡す値と `on...` の関数に分ける。表示ごとに番号を持つ。 */
function useViewProps(props: Record<string, unknown>) {
	const { style, children, ...rest } = props;
	const [box] = useState(() => ({ instance: ++lastView, handlers: {} as Record<string, unknown> }));
	const data: Record<string, unknown> = {};

	for (const [name, value] of Object.entries(rest)) {
		if (typeof value !== "function") {
			data[name] = value;
		}
	}

	box.handlers = rest;
	return { style, box, data };
}

/** 届いたイベントを、`on...` の関数に渡す。 */
function emitTo(handlers: Record<string, unknown>, name: string, value: unknown): void {
	const handler = handlers[handlerName(name)];

	if (typeof handler === "function") {
		handler(value);
	}
}

/**
 * Web のカスタム要素を、TSX の部品にする。要素は `customElements.define` で先に登録する。
 *
 * `style` 以外の属性は、要素のプロパティに渡す。要素が `dispatchEvent` した `events` の名前の
 * イベントは、`on...` の関数に `detail` を渡す。大きさは CSS で決める。Web 以外では何も
 * 表示しない。
 */
export function webElement(tag: string, events: string[] = []): Component<any> {
	return (props) => {
		const { style, box, data } = useViewProps(props);

		useEffect(() => {
			const listeners: Map<number, (name: string, value: unknown) => void> =
				((globalThis as any).__ruvoElements ??= new Map());

			listeners.set(box.instance, (name, value) => emitTo(box.handlers, name, value));

			return () => {
				listeners.delete(box.instance);
			};
		}, []);

		if (typeof (globalThis as any).customElements === "undefined") {
			return null;
		}

		return jsx("native", {
			style,
			view: `web:${tag}`,
			data: encode({ instance: box.instance, events, props: data }, MAX_VIEW),
		});
	};
}

/**
 * アプリのネイティブの UI 部品を作る。`./native/名前` の import を変換した結果が使う。
 *
 * `style` 以外の属性は、JSON にしてネイティブの部品に渡す。`on...` の関数は、部品が送るイベントを
 * 受け取る。大きさは CSS で決める。この端末に実装がなければ、何も表示しない。
 */
export function nativeView(module: string, events: string[]): Component<any> {
	return (props) => {
		const { style, box, data } = useViewProps(props);
		// `children` は OS に渡す値にならない。タブバーの絵柄のように、Engine が子を読む部品がある。

		useEffect(() => {
			const stops = events.map((name) => onNativeEvent(
				module as NativeModuleName, `v${box.instance}_${name}`,
				(value) => emitTo(box.handlers, name, value),
			));

			return () => {
				stops.forEach((stop) => stop());
			};
		}, []);

		if (!nativeAvailable(module as NativeModuleName)) {
			return null;
		}

		return jsx("native", {
			style,
			view: module,
			data: encode({ instance: box.instance, props: data }, MAX_VIEW),
			children: props.children,
		});
	};
}
