// PDF を、要素の位置に重ねて見せる部品。
// この部品を使うアプリだけに、OS の PDF 表示 (Apple では PDFKit) の Swift を組み込む。
import { documentKey, readDocument, remoteAddress } from "ruvo/document-data";
import type { DocumentSource } from "ruvo/document-data";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { callNative, nativeAvailable, nativeView } from "ruvo/native";
import { DeviceError, deviceError, host } from "ruvo/operation";
import type { DeviceErrorCode } from "ruvo/operation";
import { closeBlob, openBlob, PdfFrame, showsPdf } from "ruvo/pdf-view-web";
import { publish, useEffect, useState } from "ruvo/state";

export type { DocumentSource } from "ruvo/document-data";

export type PdfViewProps = Omit<ElementProps["view"], "children" | "onLoad" | "onError"> & {
	/** https の URL、import した PDF、`{ file: "名前" }` (ruvo/files)、`{ data }` のどれか。 */
	src: DocumentSource;
	/** 見せるページ。1 から数える。変えるとそのページへ移る。省略すると 1。 */
	page?: number;
	/** 利用者がめくって、今のページが変わったとき。Web では届かない。 */
	onPageChange?: (page: number) => void;
	/** `"fit"` で幅に合わせる。数は元の大きさに対する倍率。省略すると `"fit"`。 */
	scale?: "fit" | number;
	/** 開けたとき。Web では枚数が分からないので `null`。 */
	onLoad?: (event: { pages: number | null }) => void;
	onError?: (error: DeviceError) => void;
	/** この部品を使えない環境で表示するもの。 */
	fallback?: Child;
};

const SystemPdf = nativeView("pdf", ["load", "error", "pageChange"]);

/** ホストに預けた中身ごとに重ならない番号。 */
let last = 0;

/** ブラウザで表示するか。 */
function inBrowser(): boolean {
	return host()?.hostInfo?.name === "web";
}

/** PDF を表示できるか。iOS、macOS、Android、Web の、組み込んだアプリで true になる。 */
export function isPdfAvailable(): boolean {
	try {
		return inBrowser() ? showsPdf() : nativeAvailable("pdf");
	} catch {
		return false;
	}
}

/** 1 以上の整数にそろえる。 */
function pageOf(page: number | undefined): number {
	return page !== undefined && Number.isFinite(page) ? Math.max(1, Math.floor(page)) : 1;
}

/** 倍率を読む。幅に合わせるときは null。 */
function scaleOf(scale: PdfViewProps["scale"]): number | null {
	return typeof scale === "number" && Number.isFinite(scale)
		? Math.min(10, Math.max(0.1, scale))
		: null;
}

/** 読んだ中身をホストに預けた結果。Web では、代わりに URL を作る。 */
type Opened = { key: unknown; document: number | null; url: string | null };

/** 通信で読まない PDF を開き、使い終えたら手放す関数を返す。 */
function openDocument(
	src: DocumentSource, done: (opened: Opened) => void, fail: (error: DeviceError) => void,
): () => void {
	const key = documentKey(src);
	const reading = readDocument(src);
	const id = ++last;
	let closed = false;
	let storing = false;
	let url: string | null = null;

	reading.then(async ({ data }) => {
		if (closed) {
			return;
		}

		if (inBrowser()) {
			url = openBlob(data);
			return done({ key, document: null, url });
		}

		storing = true;
		await callNative("pdf", "store", { document: id, data });

		if (!closed) {
			done({ key, document: id, url: null });
		}
	}).catch((error: unknown) => {
		if (!closed) {
			fail(deviceError(error));
		}
	});

	return () => {
		closed = true;
		reading.cancel();

		if (url !== null) {
			closeBlob(url);
		} else if (storing) {
			callNative("pdf", "release", { document: id }).catch(() => {});
		}
	};
}

/** PDF を見せる。大きさは CSS で決め、省略すると幅いっぱいで高さ 300px。 */
export const PdfView: Component<PdfViewProps> = (props) => {
	const {
		src, page, onPageChange, scale, onLoad, onError, fallback, class: given, className, ...rest
	} = props;
	const available = isPdfAvailable();
	const key = documentKey(src);
	const remote = remoteAddress(src);
	const [opened, setOpened] = useState<Opened | null>(null);
	const [box] = useState(() => ({ onError }));

	publish(() => { box.onError = onError; });
	useEffect(() => {
		if (!available || remote !== null) {
			return;
		}

		const close = openDocument(src, setOpened, (error) => box.onError?.(error));

		return () => {
			// 同じ配列に戻っても、解放した番号や Blob の URL を再利用しない。
			setOpened(null);
			close();
		};
	}, [key, available]);

	// 前の中身を、新しい指定の間に見せない。
	const ready = opened !== null && opened.key === key ? opened : null;
	const place = { page: pageOf(page), scale: scaleOf(scale) };
	const style = { flex: 1, alignSelf: "stretch" };
	const url = remote ?? ready?.url ?? null;
	let content: Child = null;

	if (inBrowser() && url !== null) {
		content = jsx(PdfFrame, { style, state: { url, ...place }, onLoad });
	} else if (remote !== null || ready) {
		content = jsx(SystemPdf, {
			style,
			url,
			document: ready?.document ?? null,
			...place,
			onLoad,
			onPageChange,
			onError: (code: DeviceErrorCode) => onError?.(new DeviceError(code)),
		});
	}

	return jsx("view", {
		...rest,
		class: ["ruvo-pdf-view", className ?? given].filter(Boolean).join(" "),
		children: available ? content : fallback,
	});
};
