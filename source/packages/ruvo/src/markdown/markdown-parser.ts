// `ruvo/markdown` の解析。CommonMark 0.31 と GFM(表、打ち消し線、タスクリスト、URL の自動リンク、脚注)を
// 画面に依存しない木にする。手順は CommonMark の仕様書の付録(ブロックを組み立ててから行内を読む)に従う。
import { BlockParser } from "ruvo/markdown-blocks";
import { inlines } from "ruvo/markdown-inlines";
import type {
	MarkdownBlock, MarkdownDocument, MarkdownItem, MarkdownOptions, Node, State,
} from "ruvo/markdown-syntax";

export { decodeEntities } from "ruvo/markdown-syntax";
export { plainText } from "ruvo/markdown-text";
export type {
	MarkdownAlign, MarkdownBlock, MarkdownDocument, MarkdownFootnote, MarkdownInline,
	MarkdownItem, MarkdownOptions,
} from "ruvo/markdown-syntax";

/** リストの先頭に付いたチェック欄を本文から分ける。 */
function listItem(item: Node, state: State): MarkdownItem {
	const first = item.children[0];
	const task = state.gfm && first?.kind === "paragraph"
		? /^[ \t]*\[([ xX])\](?=[ \t\n]+\S)/.exec(first.text)
		: null;

	if (task) {
		first!.text = first!.text.slice(task[0].length);
	}

	const children = convert(item.children, state);

	return task ? { checked: task[1] !== " ", children } : { children };
}

/** 組み立てたブロックを、公開する形にする。 */
function convert(nodes: Node[], state: State): MarkdownBlock[] {
	const out: MarkdownBlock[] = [];

	for (const node of nodes) {
		switch (node.kind) {
			case "paragraph":
				out.push({ type: "paragraph", children: inlines(node.text, state) });

				break;
			case "heading":
				out.push({ type: "heading", level: node.level, children: inlines(node.text, state) });

				break;
			case "code": {
				const lang = node.info.split(/\s+/)[0] ?? "";

				out.push({ type: "code_block", lang, info: node.info, value: node.text });

				break;
			}
			case "html":
				out.push({ type: "html_block", value: node.text });

				break;
			case "break":
				out.push({ type: "thematic_break" });

				break;
			case "quote":
				out.push({ type: "blockquote", children: convert(node.children, state) });

				break;
			case "table":
				out.push({
					type: "table",
					align: node.align,
					head: node.head.map((cell) => inlines(cell, state)),
					rows: node.rows.map((row) => row.map((cell) => inlines(cell, state))),
				});

				break;
			case "list": {
				const data = node.list!;
				const items = node.children.map((item) => listItem(item, state));

				out.push({ type: "list", ordered: data.ordered, start: data.start, tight: node.tight, items });

				break;
			}
		}
	}

	return out;
}

/** Markdown を読んで木にする。 */
export function parseMarkdown(source: string, options: MarkdownOptions = {}): MarkdownDocument {
	const state: State = { gfm: options.gfm !== false, refs: new Map(), footnotes: new Map(), used: [] };
	const root = new BlockParser(state).parse(source);
	const children = convert(root.children, state);

	// 脚注の中の脚注も、参照された順に番号が付く。
	for (let i = 0; i < state.used.length; i++) {
		const note = state.used[i]!;

		note.children = convert(state.footnotes.get(note.label)!.children, state);
	}

	return { children, footnotes: state.used };
}
