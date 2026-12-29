// PdfView の Web 版。ブラウザの PDF の表示を iframe に出す。
import { decodeBase64 } from "ruvo/file-data";
import { webElement } from "ruvo/native";

/** 使う DOM の型。アプリには DOM の型を求めない。 */
type Frame = {
	src: string;
	style: { cssText: string };
	addEventListener(name: string, listener: () => void): void;
};
type Browser = {
	customElements?: { get(tag: string): unknown; define(tag: string, type: unknown): void };
	HTMLElement: new () => object;
	CustomEvent: new (name: string, options: { detail: unknown }) => unknown;
	Blob: new (parts: Uint8Array[], options: { type: string }) => unknown;
	URL: { createObjectURL(blob: unknown): string; revokeObjectURL(url: string): void };
	document: { createElement(tag: string): Frame };
	navigator?: { pdfViewerEnabled?: boolean };
};
type State = { url: string; page: number; scale: number | null };

const web = globalThis as unknown as Browser;
const TAG = "ruvo-pdf-view";

/** ブラウザが PDF を表示できるか。分からない古いブラウザでは、できるとみなす。 */
export function showsPdf(): boolean {
	return web.navigator?.pdfViewerEnabled !== false;
}

/** 読んだ中身を、このページの間だけ使える URL にする。PDF 以外の種類では開かない。 */
export function openBlob(data: string): string {
	return web.URL.createObjectURL(new web.Blob([decodeBase64(data)], { type: "application/pdf" }));
}

/** 使い終えた URL を手放す。 */
export function closeBlob(url: string): void {
	web.URL.revokeObjectURL(url);
}

/** 初めに見せるページと縮尺を、PDF の表示が読む形で付ける。 */
export function pdfAddress({ url, page, scale }: State): string {
	const zoom = scale === null ? "view=FitH" : `zoom=${Math.round(scale * 100)}`;

	return `${url.split("#")[0]}#page=${page}&${zoom}`;
}

/** カスタム要素を一度だけ登録する。HTMLElement がない環境では評価しない。 */
function define(): void {
	if (!web.customElements || web.customElements.get(TAG)) {
		return;
	}

	web.customElements.define(TAG, class extends web.HTMLElement {
		/** 今の URL。 */
		address = "";

		/** 指定が変わったら開き直す。PDF の表示は、後から動かす方法を持たない。 */
		set state(next: State) {
			const address = pdfAddress(next);

			if (address === this.address) {
				return;
			}

			// sandbox を付けると、ブラウザの PDF の表示は動かない。
			const frame = web.document.createElement("iframe");

			this.address = address;
			frame.style.cssText = "border: 0; width: 100%; height: 100%; display: block;";
			frame.addEventListener("load", () => {
				if (this.address === address) {
					const event = new web.CustomEvent("load", { detail: { pages: null } });

					(this as any).dispatchEvent(event);
				}
			});
			frame.src = address;
			(this as any).replaceChildren(frame);
		}
	});
}

define();

/** PDF の表示を中に持つ要素。値は `state` にまとめて渡す。 */
export const PdfFrame = webElement(TAG, ["load"]);
