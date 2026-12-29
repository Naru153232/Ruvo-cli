// WebView の Web 版。sandbox を付けた iframe をカスタム要素にする。
import { webElement } from "ruvo/native";

/** 使う DOM の型。アプリには DOM の型を求めない。 */
type Frame = {
	src: string;
	srcdoc: string;
	style: { cssText: string };
	contentWindow: unknown;
	setAttribute(name: string, value: string): void;
	addEventListener(name: string, listener: () => void): void;
};
type Browser = {
	customElements?: { get(tag: string): unknown; define(tag: string, type: unknown): void };
	HTMLElement: new () => object;
	CustomEvent: new (name: string, options: { detail: unknown }) => unknown;
	URL: new (text: string) => { origin: string };
	document: { createElement(tag: string): Frame };
	location: { origin: string };
	addEventListener(name: "message", listener: (event: PageMessage) => void): void;
	removeEventListener(name: "message", listener: (event: PageMessage) => void): void;
};
type PageMessage = { source: unknown; origin: string; data: unknown };

const web = globalThis as unknown as Browser;
const TAG = "ruvo-web-view";

/** アプリが渡した html のページから使う送り口。ほかのサイトのページには入れられない。 */
const BRIDGE = "<script>window.ruvo={postMessage:function(v){"
	+ "parent.postMessage({ruvo:JSON.stringify(v===undefined?null:v)},\"*\")}}</script>";

/** 表示中の要素。番号は、部品ごとに WebView が付ける。 */
const shown = new Map<number, { reload(): void }>();

/** スクリプトは DOCTYPE より後に置き、ページの表示の規則を変えない。 */
export function withBridge(html: string): string {
	const start = /^\s*(?:<!doctype[^>]*>)?/i.exec(html)![0].length;

	return html.slice(0, start) + BRIDGE + html.slice(start);
}

/**
 * ページに許すこと。上の画面の移動と、新しい窓は許さない。
 *
 * このアプリと同じ場所のページに allow-same-origin を付けると sandbox を外せるので、付けない。
 */
export function sandbox(address: string | null, app: string): string {
	const base = "allow-scripts allow-forms";

	return address !== null && address !== app ? `${base} allow-same-origin` : base;
}

/** 一つの部品の指定。DOM の属性と名前が重ならないように、まとめて渡す。 */
type State = { view: number; src: string | null; html: string | null };

/** カスタム要素を一度だけ登録する。HTMLElement がない環境では評価しない。 */
function define(): void {
	if (!web.customElements || web.customElements.get(TAG)) {
		return;
	}

	web.customElements.define(TAG, class extends web.HTMLElement {
		current: State | null = null;
		frame: Frame | null = null;

		/** 値が届いたら、変わった中身だけを開く。 */
		set state(next: State) {
			const last = this.current;

			this.current = next;

			if (!last) {
				shown.set(next.view, this);
				this.send("ready", null);
			}

			if (!last || last.src !== next.src || last.html !== next.html) {
				this.reload();
			}
		}

		/** SDK にイベントを送る。 */
		send(name: string, detail: unknown): void {
			(this as any).dispatchEvent(new web.CustomEvent(name, { detail }));
		}

		/** この iframe から届いた値だけを渡す。 */
		receive = (event: PageMessage): void => {
			const text = (event.data as { ruvo?: unknown } | null)?.ruvo;

			if (this.frame && event.source === this.frame.contentWindow && typeof text === "string") {
				this.send("message", { data: text, origin: event.origin });
			}
		};

		connectedCallback(): void {
			web.addEventListener("message", this.receive);
		}

		disconnectedCallback(): void {
			web.removeEventListener("message", this.receive);

			if (this.current && shown.get(this.current.view) === this) {
				shown.delete(this.current.view);
			}
		}

		/** 初めの中身を開き直す。sandbox は iframe を作るときに決まるので、毎回作り直す。 */
		reload(): void {
			const { src, html } = this.current!;
			const frame = web.document.createElement("iframe");
			const origin = src === null ? null : new web.URL(src).origin;

			frame.setAttribute("sandbox", sandbox(origin, web.location.origin));
			frame.setAttribute("referrerpolicy", "strict-origin-when-cross-origin");
			frame.style.cssText = "border: 0; width: 100%; height: 100%; display: block;";
			frame.addEventListener("load", () => {
				if (this.frame !== frame) {
					return;
				}

				const url = src ?? "";

				// 別のサイトの中の移動先と題名は、ブラウザが教えない。
				this.send("navigate", { url, title: "", canGoBack: false, canGoForward: false });
				this.send("load", { url, title: "" });
			});

			if (src !== null) {
				frame.src = src;
			} else {
				frame.srcdoc = withBridge(html ?? "");
			}

			this.frame = frame;
			this.send("loadStart", { url: src ?? "" });
			(this as any).replaceChildren(frame);
		}
	});
}

define();

/** 要素の一つを読み直す。 */
export function reloadFrame(view: number): void {
	shown.get(view)?.reload();
}

/** iframe を中に持つ要素。値は `state` にまとめて渡す。 */
export const WebFrame = webElement(TAG, ["ready", "loadStart", "load", "navigate", "message"]);
