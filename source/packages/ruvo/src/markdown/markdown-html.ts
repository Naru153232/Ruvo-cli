// `ruvo/markdown` の HTML。Markdown の中に書いた HTML を、画面で表示できる要素に置き換える。
// 知らない要素は中身だけを残し、スクリプトなどは中身ごと捨てる。HTML はどこでも実行しない。
import { decodeEntities } from "ruvo/markdown-parser";
import type { MarkdownBlock, MarkdownDocument, MarkdownInline, MarkdownItem } from "ruvo/markdown-parser";

/** HTML の要素。`children` には文字と、Markdown から読んだ要素も入る。 */
type Element = { tag: string; attributes: Record<string, string>; children: Part[] };

type Part = Element | string | { block: MarkdownBlock } | { inline: MarkdownInline };

type Token = { open: string; attributes: Record<string, string>; closed: boolean } | { close: string };

const VOID = /^(?:area|base|br|col|embed|hr|img|input|link|meta|source|track|wbr)$/;
const DROPPED = /^(?:script|style|iframe|textarea|noembed|noframes|title|xmp|plaintext|template|object|head)$/;
const INLINE = /^(?:a|abbr|b|bdi|bdo|br|cite|code|data|del|dfn|em|font|i|img|ins|kbd|label|mark|q|s|samp|small|span|strike|strong|sub|sup|time|tt|u|var|picture|source)$/;

/** 文字列を、タグと文字に分ける。 */
function tokenize(html: string): (Token | string)[] {
	const out: (Token | string)[] = [];
	const pattern = /<!--[\s\S]*?(?:-->|$)|<![\s\S]*?>|<\?[\s\S]*?>|<\/([A-Za-z][A-Za-z0-9-]*)[^>]*>|<([A-Za-z][A-Za-z0-9-]*)((?:"[^"]*"|'[^']*'|[^'">])*)>/g;
	let done = 0;

	for (let found = pattern.exec(html); found; found = pattern.exec(html)) {
		if (found.index > done) {
			out.push(html.slice(done, found.index));
		}

		done = pattern.lastIndex;

		if (found[1]) {
			out.push({ close: found[1].toLowerCase() });
		} else if (found[2]) {
			const attributes: Record<string, string> = {};
			const source = found[3]!;

			for (const item of source.matchAll(/([^\s"'=<>`/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g)) {
				attributes[item[1]!.toLowerCase()] = decodeEntities(item[2] ?? item[3] ?? item[4] ?? "");
			}

			out.push({ open: found[2].toLowerCase(), attributes, closed: source.endsWith("/") });
		}
	}

	if (done < html.length) {
		out.push(html.slice(done));
	}

	return out;
}

/** 開きタグと閉じタグを対にして、木にする。閉じていない要素は、末尾で閉じる。 */
function tree(tokens: (Token | Part)[]): Part[] {
	const root: Element = { tag: "", attributes: {}, children: [] };
	const stack = [root];

	for (const token of tokens) {
		const top = stack[stack.length - 1]!;

		if (typeof token === "string" || "block" in token || "inline" in token || "tag" in token) {
			top.children.push(token);
		} else if ("close" in token) {
			const at = stack.map((element) => element.tag).lastIndexOf(token.close);

			if (at > 0) {
				stack.length = at;
			}
		} else {
			// `<li>` や `<td>` は、次の同じ要素が来たら閉じる。
			if (top.tag === token.open && /^(?:li|p|tr|td|th)$/.test(token.open)) {
				stack.pop();
			}

			const element: Element = { tag: token.open, attributes: token.attributes, children: [] };

			stack[stack.length - 1]!.children.push(element);

			if (!token.closed && !VOID.test(token.open)) {
				stack.push(element);
			}
		}
	}

	return root.children;
}

/** 画像の指定を読む。 */
function image(element: Element): MarkdownInline {
	const { src = "", alt = "", title = "", width, height } = element.attributes;
	const size = (value: string | undefined) => (value && /^\d+(?:px)?$/.test(value) ? parseInt(value, 10) : undefined);

	return { type: "image", src, alt, title, width: size(width), height: size(height) };
}

/** 文字だけを取り出す。`pre` の中身に使う。 */
function rawText(parts: Part[]): string {
	return parts
		.map((part) => {
			if (typeof part === "string") {
				return decodeEntities(part);
			}

			if ("tag" in part) {
				return part.tag === "br" ? "\n" : rawText(part.children);
			}

			return "";
		})
		.join("");
}

/** 行内の要素にする。 */
function toInlines(parts: Part[]): MarkdownInline[] {
	const out: MarkdownInline[] = [];

	for (const part of parts) {
		if (typeof part === "string") {
			out.push({ type: "text", value: decodeEntities(part.replace(/[ \t\r\n]+/g, " ")) });
		} else if ("inline" in part) {
			out.push(part.inline);
		} else if ("block" in part) {
			const block = part.block;

			if (block.type === "paragraph" || block.type === "heading") {
				out.push(...block.children);
			}
		} else if (!DROPPED.test(part.tag)) {
			const tag = part.tag;

			if (tag === "img") {
				out.push(image(part));
			} else if (tag === "br") {
				out.push({ type: "break" });
			} else if (tag === "code" || tag === "kbd" || tag === "tt" || tag === "samp") {
				out.push({ type: "code", value: rawText(part.children) });
			} else {
				const children = toInlines(part.children);

				if (tag === "b" || tag === "strong") {
					out.push({ type: "strong", children });
				} else if (tag === "i" || tag === "em" || tag === "cite" || tag === "var") {
					out.push({ type: "emphasis", children });
				} else if (tag === "s" || tag === "del" || tag === "strike") {
					out.push({ type: "delete", children });
				} else if (tag === "a" && part.attributes.href) {
					out.push({ type: "link", href: part.attributes.href, title: part.attributes.title ?? "", children });
				} else {
					out.push(...children);
				}
			}
		}
	}

	return out;
}

/** 中身のある要素だけを選んで、指定のタグを返す。 */
function elements(parts: Part[], tag: RegExp): Element[] {
	return parts.flatMap((part) => {
		if (typeof part === "string" || !("tag" in part)) {
			return [];
		}

		return tag.test(part.tag) ? [part] : elements(part.children, tag);
	});
}

/** 見える文字や画像があるか。 */
function visible(nodes: MarkdownInline[]): boolean {
	return nodes.some((node) => node.type !== "softbreak" && (node.type !== "text" || node.value.trim() !== ""));
}

/** ブロックにする。続く行内の要素は、1 つの段落にまとめる。 */
function toBlocks(parts: Part[]): MarkdownBlock[] {
	const out: MarkdownBlock[] = [];
	let run: Part[] = [];

	const flush = () => {
		const children = toInlines(run);
		const first = children[0];
		const last = children[children.length - 1];

		run = [];

		if (first?.type === "text") {
			first.value = first.value.trimStart();
		}

		if (last?.type === "text") {
			last.value = last.value.trimEnd();
		}

		if (visible(children)) {
			out.push({ type: "paragraph", children });
		}
	};

	for (const part of parts) {
		if (typeof part === "string" || "inline" in part || ("tag" in part && INLINE.test(part.tag))) {
			run.push(part);

			continue;
		}

		flush();

		if ("block" in part) {
			out.push(part.block);

			continue;
		}

		const { tag, attributes, children } = part;

		if (DROPPED.test(tag)) {
			continue;
		}

		if (/^h[1-6]$/.test(tag)) {
			out.push({ type: "heading", level: Number(tag[1]), children: toInlines(children) });
		} else if (tag === "hr") {
			out.push({ type: "thematic_break" });
		} else if (tag === "pre") {
			const code = elements(children, /^code$/)[0];
			const lang = /language-([\w+-]+)/.exec(code?.attributes.class ?? "")?.[1] ?? "";

			out.push({ type: "code_block", lang, info: lang, value: rawText(children).replace(/^\n/, "") });
		} else if (tag === "blockquote") {
			out.push({ type: "blockquote", children: toBlocks(children) });
		} else if (tag === "ul" || tag === "ol") {
			const items: MarkdownItem[] = elements(children, /^li$/).map((item) => ({ children: toBlocks(item.children) }));

			out.push({ type: "list", ordered: tag === "ol", start: Number(attributes.start) || 1, tight: true, items });
		} else if (tag === "table") {
			const rows = elements(children, /^tr$/).map((row) => elements(row.children, /^t[dh]$/).map((cell) => toInlines(cell.children)));
			const width = Math.max(0, ...rows.map((row) => row.length));

			if (width) {
				const full = rows.map((row) => Array.from({ length: width }, (_, i) => row[i] ?? []));

				out.push({ type: "table", align: Array.from({ length: width }, () => null), head: full[0]!, rows: full.slice(1) });
			}
		} else if (tag === "details") {
			const summary = elements(children, /^summary$/)[0];

			out.push({
				type: "details",
				open: "open" in attributes,
				summary: summary ? toInlines(summary.children) : [],
				children: toBlocks(children.filter((child) => child !== summary)),
			});
		} else {
			out.push(...toBlocks(children));
		}
	}

	flush();

	return out;
}

/** 行内の HTML を置き換える。 */
function inlineList(nodes: MarkdownInline[]): MarkdownInline[] {
	const tokens: (Token | Part)[] = [];
	let found = false;

	for (const node of nodes) {
		if (node.type === "html") {
			found = true;

			for (const token of tokenize(node.value)) {
				tokens.push(token);
			}
		} else {
			if ("children" in node) {
				node.children = inlineList(node.children);
			}

			tokens.push({ inline: node });
		}
	}

	return found ? toInlines(tree(tokens)) : nodes;
}

/** ブロックの並びの HTML を置き換える。空行を挟んだ開きと閉じも、対にする。 */
function blockList(blocks: MarkdownBlock[]): MarkdownBlock[] {
	const tokens: (Token | Part)[] = [];
	let found = false;

	for (const block of blocks) {
		if (block.type === "html_block") {
			found = true;

			for (const token of tokenize(block.value)) {
				tokens.push(token);
			}

			continue;
		}

		if (block.type === "paragraph" || block.type === "heading") {
			block.children = inlineList(block.children);
		} else if (block.type === "blockquote") {
			block.children = blockList(block.children);
		} else if (block.type === "list") {
			for (const item of block.items) {
				item.children = blockList(item.children);
			}
		} else if (block.type === "table") {
			block.head = block.head.map(inlineList);
			block.rows = block.rows.map((row) => row.map(inlineList));
		}

		tokens.push({ block });
	}

	return found ? toBlocks(tree(tokens)) : blocks;
}

/** 読んだ文書の HTML を、表示できる要素に置き換える。 */
export function applyHtml(document: MarkdownDocument): MarkdownDocument {
	return {
		children: blockList(document.children),
		footnotes: document.footnotes.map((note) => ({ ...note, children: blockList(note.children) })),
	};
}
