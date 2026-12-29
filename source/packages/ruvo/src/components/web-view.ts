// Web のページを、要素の位置に重ねて見せる部品。画面そのものを作る道具ではない。
// この部品を使うアプリだけに、OS の Web 表示 (Apple では WebKit) の Swift を組み込む。
import { isWebAddress } from "ruvo/document-data";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { callNative, nativeAvailable, nativeView } from "ruvo/native";
import { DeviceError, host, task } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
import { useEffect, useState } from "ruvo/state";
import { reloadFrame, WebFrame } from "ruvo/web-view-web";

/** 今のページ。Web 版では `src` の値と、進めない印だけが届く。 */
export type WebViewNavigation = {
	url: string;
	title: string;
	canGoBack: boolean;
	canGoForward: boolean;
};

/** ページが `window.ruvo.postMessage(値)` で送った値。信用せずに形を確かめて使う。 */
export type WebViewMessage = {
	/** JSON にできる値。 */
	data: unknown;
	/** 送ったページの場所。`https://example.com` の形。`html` のページでは空。 */
	origin: string;
};

/** 表示中のページの操作。 */
export type WebViewHandle = {
	goBack(): void;
	goForward(): void;
	reload(): void;
	stop(): void;
	/** ページの中で JavaScript を実行し、JSON にできる結果を返す。Web 版では使えない。 */
	evaluate(code: string): DeviceTask<unknown>;
};

export type WebViewProps = Omit<ElementProps["view"], "children" | "onLoad" | "onError"> & {
	/** 開く URL。`http://` は設定の `allowHttp` があるときだけ開く。変えると開き直す。 */
	src?: string;
	/** URL の代わりに見せる HTML。`src` があれば使わない。 */
	html?: string;
	/** ページの中から移れるホスト名。`example.com` か `*.example.com`。省くとどこへでも移れる。 */
	allowedHosts?: string[];
	/** ページの中から移る前に呼ぶ。`true` を返した行き先だけを開く。 */
	allowsLink?: (url: string) => boolean;
	onLoadStart?: (event: { url: string }) => void;
	onLoad?: (event: { url: string; title: string }) => void;
	/** 開けなかったとき。設定がなくて `http://` を断ったときの `code` は `denied`。 */
	onError?: (error: DeviceError) => void;
	/** URL、題名、戻れるかどうかが変わったとき。 */
	onNavigate?: (event: WebViewNavigation) => void;
	onMessage?: (event: WebViewMessage) => void;
	/** 操作の窓口を受け取る。表示を作り直すたびに新しいものが届く。 */
	onReady?: (handle: WebViewHandle) => void;
	/** この部品を使えない環境で表示するもの。 */
	fallback?: Child;
};

/** ホストに渡す属性とイベントの名前。形は docs/decisions/native-pages.md に書く。 */
const SystemWebView = nativeView(
	"webView", ["ready", "loadStart", "load", "error", "navigate", "message", "link"],
);

/** 部品ごとに重ならない番号。操作の相手を選ぶのに使う。 */
let last = 0;

/** iframe で表示するブラウザか。 */
function inBrowser(): boolean {
	return host()?.hostInfo?.name === "web";
}

/** Web のページを表示できるか。iOS、macOS、Android、Web の、組み込んだアプリで true になる。 */
export function isWebViewAvailable(): boolean {
	try {
		return inBrowser() || nativeAvailable("webView");
	} catch {
		return false;
	}
}

/** 番号の部品を操作する窓口を作る。 */
function handleFor(view: number): WebViewHandle {
	const send = (method: string): void => {
		// 閉じた後の操作は、何もしない。
		callNative("webView", method, { view }).catch(() => {});
	};

	if (inBrowser()) {
		// ほかのサイトの iframe には、親からできる操作がほとんどない。
		return {
			goBack() {},
			goForward() {},
			reload: () => reloadFrame(view),
			stop() {},
			evaluate: () => task(() => {
				throw new DeviceError("unavailable");
			}),
		};
	}

	return {
		goBack: () => send("goBack"),
		goForward: () => send("goForward"),
		reload: () => send("reload"),
		stop: () => send("stop"),
		evaluate: (code) => callNative("webView", "evaluate", { view, code }),
	};
}

/** ページが送った文字列を値に戻す。ページは何でも送れるので、読めないものは捨てる。 */
function readMessage(event: { data: string; origin: string }): WebViewMessage | null {
	try {
		const origin = event.origin === "null" ? "" : event.origin;

		return { data: JSON.parse(event.data), origin };
	} catch {
		return null;
	}
}

/** 移ってよいかをアプリに聞く。返事が true でなければ断る。 */
function permits(ask: WebViewProps["allowsLink"], url: string): boolean {
	return ask === undefined || ask(url) === true;
}

/** Web のページを見せる。大きさは CSS で決め、省略すると幅いっぱいで高さ 300px。 */
export const WebView: Component<WebViewProps> = (props) => {
	const {
		src, html, allowedHosts, allowsLink, onLoadStart, onLoad, onError, onNavigate, onMessage,
		onReady, fallback, class: given, className, ...rest
	} = props;
	const [view] = useState(() => ++last);
	const available = isWebViewAvailable();
	const valid = src === undefined ? typeof html === "string" : isWebAddress(src);

	useEffect(() => {
		if (available && !valid) {
			onError?.(new DeviceError("invalid"));
		}
	}, [src, valid]);

	const events = {
		onReady: () => onReady?.(handleFor(view)),
		onLoadStart,
		onLoad,
		onNavigate,
		onMessage(event: { data: string; origin: string }) {
			const message = readMessage(event);

			if (message) {
				onMessage?.(message);
			}
		},
	};
	let content: Child = null;

	if (available && valid) {
		const style = { flex: 1, alignSelf: "stretch" };
		const page = { src: src ?? null, html: src === undefined ? html! : null };

		content = inBrowser()
			? jsx(WebFrame, { style, state: { view, ...page }, ...events })
			: jsx(SystemWebView, {
				style,
				view,
				...page,
				allowedHosts: allowedHosts ?? null,
				// 聞く関数があるときだけ、ホストは返事を待つ。
				asks: allowsLink !== undefined,
				...events,
				onError: (code: DeviceErrorCode) => onError?.(new DeviceError(code)),
				onLink(event: { token: number; url: string }) {
					let allow = false;

					try {
						allow = permits(allowsLink, event.url);
					} finally {
						callNative("webView", "decide", { view, token: event.token, allow }).catch(() => {});
					}
				},
			});
	}

	return jsx("view", {
		...rest,
		class: ["ruvo-web-view", className ?? given].filter(Boolean).join(" "),
		children: available ? content : fallback,
	});
};
