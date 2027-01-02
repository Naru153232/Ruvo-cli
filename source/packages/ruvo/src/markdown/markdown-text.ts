// 行内の文字の結合、書式を除いた文字の取り出し、GFM の自動リンクを扱う。
import type { MarkdownInline } from "ruvo/markdown-syntax";

/** 隣り合う文字をまとめ、空の文字を除く。 */
export function merge(nodes: MarkdownInline[]): MarkdownInline[] {
	const out: MarkdownInline[] = [];

	for (const node of nodes) {
		const last = out[out.length - 1];

		if (node.type === "text") {
			if (!node.value) {
				continue;
			}

			if (last?.type === "text") {
				last.value += node.value;

				continue;
			}

			out.push({ type: "text", value: node.value });
		} else {
			if (node.type === "emphasis" || node.type === "strong" || node.type === "delete") {
				node.children = merge(node.children);
			}

			out.push(node);
		}
	}

	return out;
}

/** 書式を除いた文字だけを取り出す。画像の代わりの文字や見出しの名前に使う。 */
export function plainText(nodes: readonly MarkdownInline[]): string {
	return nodes
		.map((node) => {
			if (node.type === "text" || node.type === "code") {
				return node.value;
			}

			if (node.type === "image") {
				return node.alt;
			}

			if (node.type === "softbreak" || node.type === "break") {
				return "\n";
			}

			return "children" in node ? plainText(node.children) : "";
		})
		.join("");
}

/** URL の後ろに付いた句読点と、対応しない閉じかっこを除く。 */
function trimLink(url: string): string {
	for (;;) {
		const last = url[url.length - 1];
		const entity = last === ";" ? /&[a-zA-Z0-9]+;$/.exec(url) : null;

		if (entity) {
			url = url.slice(0, -entity[0].length);
		} else if (last && "?!.,:*_~'\";".includes(last)) {
			url = url.slice(0, -1);
		} else if (last === ")" && url.split(")").length > url.split("(").length) {
			url = url.slice(0, -1);
		} else {
			return url;
		}
	}
}

// 日本語の文章に続けて書いた URL は、全角の文字の手前で終える。
const BARE = /(?:(?:https?|ftp):\/\/|www\.)[^\s<\u3000-\u30ff\u4e00-\u9fff\uff00-\uffef]+|(?:mailto:|xmpp:)?[A-Za-z0-9._+-]+@[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)+/g;

/** 文字の中の URL とメールアドレスをリンクにする(GFM)。 */
function autolink(value: string, previous: string): MarkdownInline[] {
	const out: MarkdownInline[] = [];
	let done = 0;

	BARE.lastIndex = 0;

	for (let found = BARE.exec(value); found; found = BARE.exec(value)) {
		const raw = found[0];
		const web = /^(?:(?:https?|ftp):\/\/|www\.)/.test(raw);
		const before = found.index ? value[found.index - 1]! : previous;
		let label = raw;

		if (web) {
			label = trimLink(raw);

			const host = label.replace(/^[a-z]+:\/\//, "").split(/[/?#]/)[0]!;
			const parts = host.split(".");

			if ((raw.startsWith("www.") && parts.length < 2) || !host || parts.slice(-2).some((part) => part.includes("_"))) {
				continue;
			}

			if (before && !/[\s*_~(（「、。]|[^\x00-\x7f]/.test(before)) {
				continue;
			}
		} else {
			label = raw.replace(/\.+$/, "");

			if (/[-_]$/.test(label) || /[A-Za-z0-9/]/.test(before)) {
				continue;
			}
		}

		const href = label.startsWith("www.") ? `http://${label}` : web || /^(?:mailto|xmpp):/.test(label) ? label : `mailto:${label}`;

		if (found.index > done) {
			out.push({ type: "text", value: value.slice(done, found.index) });
		}

		out.push({ type: "link", href, title: "", children: [{ type: "text", value: label }] });
		done = found.index + label.length;
		BARE.lastIndex = done;
	}

	if (done < value.length) {
		out.push({ type: "text", value: value.slice(done) });
	}

	return out;
}

/** リンクの外の文字に、自動リンクを適用する。 */
export function linkify(nodes: MarkdownInline[]): MarkdownInline[] {
	const out: MarkdownInline[] = [];

	for (const node of nodes) {
		if (node.type === "text") {
			const last = out[out.length - 1];

			out.push(...autolink(node.value, last && last.type !== "softbreak" && last.type !== "break" ? " " : ""));
		} else {
			if (node.type === "emphasis" || node.type === "strong" || node.type === "delete") {
				node.children = linkify(node.children);
			}

			out.push(node);
		}
	}

	return out;
}
