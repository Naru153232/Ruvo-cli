// `ruvo/markdown`。Markdown(CommonMark と GFM、脚注、HTML の一部)を画面の部品で表示する。
// 見た目の既定値は Engine の default.css の `ruvo-md-*` にあり、アプリの CSS はいつも優先する。
import { Clipboard } from "ruvo/clipboard";
import { jsx, withParts } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, Parts, VNode } from "ruvo/jsx-runtime";
import { Linking } from "ruvo/linking";
import { highlightCode } from "ruvo/markdown-highlight";
import { applyHtml } from "ruvo/markdown-html";
import { parseMarkdown, plainText } from "ruvo/markdown-parser";
import type { MarkdownAlign, MarkdownBlock, MarkdownInline, MarkdownItem } from "ruvo/markdown-parser";
import { useMemo, useState } from "ruvo/state";

export { highlightCode, parseMarkdown };
export type { MarkdownToken } from "ruvo/markdown-highlight";
export type {
	MarkdownAlign,
	MarkdownBlock,
	MarkdownDocument,
	MarkdownFootnote,
	MarkdownInline,
	MarkdownItem,
	MarkdownOptions,
} from "ruvo/markdown-parser";

export type MarkdownProps = Omit<ElementProps["view"], "children"> & Parts<
	"heading" | "paragraph" | "link" | "code" | "pre" | "preHead" | "lang" | "copy" | "quote" | "list" | "item" | "marker" | "check" | "table" | "row" | "cell" | "rule" | "image"
> & {
	/** 表示する Markdown。`children` に文字列で書いてもよい。 */
	source?: string;
	children?: string;
	/** GFM の拡張と脚注を読むか。省略すると `true`。 */
	gfm?: boolean;
	/** 中に書いた HTML を表示に使うか。省略すると `true`。`false` は HTML を捨てる。 */
	html?: boolean;
	/** コードに色を付けるか。省略すると `true`。 */
	highlight?: boolean;
	/** コードの枠にコピーのボタンを付けるか。省略すると `true`。 */
	copyable?: boolean;
	/** コピーのボタンの文字。省略すると `Copy` と `Copied`。 */
	copyLabel?: string;
	copiedLabel?: string;
	/** リンクを押したときの処理。省略すると、`https` などの URL を OS のアプリで開く。 */
	onLinkPress?: (href: string) => void;
	/** 画像の URL を置き換える。`import` した画像や、相対パスの先の指定に使う。 */
	resolveImage?: (src: string) => string | undefined;
	/** コードの枠を自分で描く。`undefined` を返すと、いつもの枠になる。 */
	renderCode?: (code: string, lang: string, info: string) => Child | undefined;
	/** 見出しを自分で描く。`content` は書式を付けた中身。`undefined` を返すと、いつもの見出し。 */
	renderHeading?: (level: number, text: string, content: Child) => Child | undefined;
	/** 表を自分で描く。`undefined` を返すと、いつもの表になる。 */
	renderTable?: (table: MarkdownTable) => Child | undefined;
};

/** `renderTable` が受け取る表。`head` と `rows` は書式を付けた中身、`text` が付くものは文字だけ。 */
export type MarkdownTable = {
	head: Child[];
	rows: Child[][];
	headText: string[];
	rowsText: string[][];
	align: MarkdownAlign[];
};

type Options = MarkdownProps;

/** 押したリンクを開く。 */
function follow(href: string, options: Options): void {
	if (options.onLinkPress) {
		options.onLinkPress(href);
	} else if (/^(?:https?:\/\/|mailto:|tel:|sms:)/i.test(href)) {
		// 開けなくても、表示は変えない。
		Linking.openURL(href.replace(/[^!-~]+/g, (text) => encodeURIComponent(text))).catch(() => undefined);
	}
}

/** 画像。読み込めないときは、代わりの文字を出す。 */
const Picture: Component<{ src: string; alt: string; width?: number; height?: number }> = ({ src, alt, width, height }) => {
	const [failed, setFailed] = useState("");

	if (!src || failed === src) {
		return jsx("text", { class: "ruvo-md-alt", children: alt });
	}

	const style: Record<string, string> = {};

	if (width) {
		style.width = `${width}px`;
	}

	if (height) {
		style.height = `${height}px`;
	}

	return jsx("image", { class: "ruvo-md-image", src, alt, style, onError: () => setFailed(src) });
};

/** 画像を含むか。 */
function hasImage(nodes: MarkdownInline[]): boolean {
	return nodes.some((node) => node.type === "image" || ("children" in node && hasImage(node.children)));
}

/** 行内の要素を、`Text` の中身にする。 */
function spans(nodes: MarkdownInline[], options: Options): Child[] {
	return nodes.map((node): Child => {
		switch (node.type) {
			case "text":
				return node.value;
			case "code":
				return jsx("text", { class: "ruvo-md-code", children: node.value });
			case "emphasis":
				return jsx("text", { class: "ruvo-md-em", children: spans(node.children, options) });
			case "strong":
				return jsx("text", { class: "ruvo-md-strong", children: spans(node.children, options) });
			case "delete":
				return jsx("text", { class: "ruvo-md-del", children: spans(node.children, options) });
			case "link":
				return jsx("text", {
					class: "ruvo-md-link",
					role: "link",
					onPress: () => follow(node.href, options),
					children: spans(node.children, options),
				});
			case "softbreak":
				return " ";
			case "break":
				return "\n";
			case "footnote":
				return jsx("text", { class: "ruvo-md-ref", children: `[${node.number}]` });
			case "image":
				return node.alt;
			default:
				return null;
		}
	});
}

/** 段落。画像があるときは、文字と画像を横に並べて折り返す。 */
function flow(nodes: MarkdownInline[], className: string, options: Options, href?: string): VNode {
	if (!hasImage(nodes)) {
		return jsx("text", {
			class: className,
			children: href === undefined
				? spans(nodes, options)
				: jsx("text", { class: "ruvo-md-link", role: "link", onPress: () => follow(href, options), children: spans(nodes, options) }),
		});
	}

	const parts: Child[] = [];
	let run: MarkdownInline[] = [];

	const flush = () => {
		if (plainText(run).trim()) {
			parts.push(flow(run, className, options, href));
		}

		run = [];
	};

	for (const node of nodes) {
		if (node.type === "image") {
			flush();

			const picture = jsx(Picture, {
				src: options.resolveImage?.(node.src) ?? node.src,
				alt: node.alt,
				width: node.width,
				height: node.height,
			});

			parts.push(href === undefined
				? picture
				: jsx("view", { class: "ruvo-md-image-link", role: "link", tabIndex: 0, onPress: () => follow(href, options), children: picture }));
		} else if ("children" in node && hasImage(node.children)) {
			flush();
			parts.push(flow(node.children, className, options, node.type === "link" ? node.href : href));
		} else {
			run.push(node);
		}
	}

	flush();

	return jsx("view", { class: "ruvo-md-flow", children: parts });
}

/** コードの枠。言語の名前とコピーのボタンを上に置く。 */
const CodeBlock: Component<{ code: string; lang: string; options: Options }> = ({ code, lang, options }) => {
	const [copied, setCopied] = useState("");
	const tokens = useMemo(() => (options.highlight === false ? [[code] as [string]] : highlightCode(code, lang)), [code, lang, options.highlight]);
	const copyable = options.copyable !== false && Clipboard.isAvailable();
	const copy = () => {
		Clipboard.writeText(code).then(() => setCopied(code), () => undefined);
	};

	return jsx("view", {
		class: "ruvo-md-pre",
		children: [
			lang || copyable
				? jsx("view", {
					class: "ruvo-md-pre-head",
					children: [
						jsx("text", { class: "ruvo-md-lang", children: lang }),
						copyable
							? jsx("button", {
								class: "ruvo-md-copy",
								onPress: copy,
								children: copied === code ? options.copiedLabel ?? "Copied" : options.copyLabel ?? "Copy",
							})
							: null,
					],
				})
				: null,
			jsx("view", {
				class: "ruvo-md-pre-scroll",
				children: jsx("text", {
					class: "ruvo-md-pre-text",
					children: tokens.map(([text, kind]) => (kind ? jsx("text", { class: `ruvo-md-tok-${kind}`, children: text }) : text)),
				}),
			}),
		],
	});
};

/** 開閉できる `<details>`。 */
const Details: Component<{ block: Extract<MarkdownBlock, { type: "details" }>; options: Options }> = ({ block, options }) => {
	const [open, setOpen] = useState(block.open);
	const summary = block.summary.length ? spans(block.summary, options) : "Details";

	return jsx("view", {
		class: "ruvo-md-details",
		children: [
			jsx("view", {
				class: "ruvo-md-summary",
				role: "button",
				tabIndex: 0,
				onPress: () => setOpen(!open),
				children: jsx("text", { children: [open ? "▼ " : "▶ ", summary] }),
			}),
			open ? jsx("view", { class: "ruvo-md-details-body", children: blocks(block.children, options) }) : null,
		],
	});
};

/** リストの 1 項目の印。 */
function marker(item: MarkdownItem, ordered: boolean, number: number): VNode {
	if (item.checked !== undefined) {
		return jsx("view", {
			class: item.checked ? "ruvo-md-check ruvo-md-checked" : "ruvo-md-check",
			role: "checkbox",
			"aria-checked": item.checked,
			children: item.checked ? jsx("text", { class: "ruvo-md-check-mark", children: "✓" }) : null,
		});
	}

	return jsx("text", { class: "ruvo-md-marker", children: ordered ? `${number}.` : "•" });
}

/** 段落などの並びを描く。`tight` のリストの段落は、間を空けない。 */
function blocks(list: MarkdownBlock[], options: Options): Child[] {
	return list.map((block): Child => {
		switch (block.type) {
			case "paragraph":
				return flow(block.children, "ruvo-md-p", options);
			case "heading": {
				const content = flow(block.children, `ruvo-md-h ruvo-md-h${block.level}`, options);
				const custom = options.renderHeading?.(block.level, plainText(block.children), content);

				return custom === undefined ? jsx("view", { class: "ruvo-md-heading", role: "heading", children: content }) : custom;
			}
			case "code_block": {
				const code = block.value.replace(/\n$/, "").replace(/\t/g, "    ");
				const custom = options.renderCode?.(code, block.lang, block.info);

				return custom === undefined ? jsx(CodeBlock, { code, lang: block.lang, options }) : custom;
			}
			case "blockquote":
				return jsx("view", { class: "ruvo-md-quote", children: blocks(block.children, options) });
			case "list":
				return jsx("view", {
					class: block.tight ? "ruvo-md-list ruvo-md-tight" : "ruvo-md-list",
					role: "list",
					children: block.items.map((item, i) =>
						jsx("view", {
							class: "ruvo-md-item",
							role: "listitem",
							children: [
								marker(item, block.ordered, block.start + i),
								jsx("view", {
									class: block.tight ? "ruvo-md-item-body ruvo-md-item-tight" : "ruvo-md-item-body",
									children: blocks(item.children, options),
								}),
							],
						}),
					),
				});
			case "table": {
				const content = (cell: MarkdownInline[], i: number) =>
					flow(cell, `ruvo-md-cell-text ruvo-md-align-${block.align[i] ?? "default"}`, options);
				const custom = options.renderTable?.({
					head: block.head.map(content),
					rows: block.rows.map((cells) => cells.map(content)),
					headText: block.head.map(plainText),
					rowsText: block.rows.map((cells) => cells.map(plainText)),
					align: block.align,
				});

				if (custom !== undefined) {
					return custom;
				}

				const row = (cells: MarkdownInline[][], className: string) =>
					jsx("view", {
						class: className,
						children: cells.map((cell, i) =>
							jsx("view", { class: "ruvo-md-cell", children: content(cell, i) }),
						),
					});

				return jsx("view", {
					class: "ruvo-md-table",
					children: [row(block.head, "ruvo-md-row ruvo-md-head"), ...block.rows.map((cells) => row(cells, "ruvo-md-row"))],
				});
			}
			case "thematic_break":
				return jsx("view", { class: "ruvo-md-hr" });
			case "details":
				return jsx(Details, { block, options });
			default:
				return null;
		}
	});
}

/** `<Markdown source={text} />` のように、Markdown の文章を表示する。 */
export const Markdown: Component<MarkdownProps> = (props) => {
	const {
		source, children, gfm = true, html = true, highlight: _highlight, copyable: _copyable,
		copyLabel: _copyLabel, copiedLabel: _copiedLabel, onLinkPress: _onLinkPress,
		resolveImage: _resolveImage, renderCode: _renderCode, renderHeading: _renderHeading,
		renderTable: _renderTable,
		class: given, className, ...rest
	} = props;
	const text = source ?? children ?? "";
	const document = useMemo(() => {
		const parsed = parseMarkdown(text, { gfm });

		if (html) {
			return applyHtml(parsed);
		}

		return parsed;
	}, [text, gfm, html]);
	const custom = className ?? given;

	return jsx("view", {
		...rest,
		class: custom ? `ruvo-md ${custom}` : "ruvo-md",
		children: [
			...blocks(document.children, props),
			document.footnotes.length
				? jsx("view", {
					class: "ruvo-md-footnotes",
					children: document.footnotes.map((note) =>
						jsx("view", {
							class: "ruvo-md-item",
							children: [
								jsx("text", { class: "ruvo-md-marker", children: `${note.number}.` }),
								jsx("view", { class: "ruvo-md-item-body", children: blocks(note.children, props) }),
							],
						}),
					),
				})
				: null,
		],
	});
};

withParts(Markdown, {
	heading: "ruvo-md-heading",
	paragraph: "ruvo-md-p",
	link: "ruvo-md-link",
	code: "ruvo-md-code",
	pre: "ruvo-md-pre",
	preHead: "ruvo-md-pre-head",
	lang: "ruvo-md-lang",
	copy: "ruvo-md-copy",
	quote: "ruvo-md-quote",
	list: "ruvo-md-list",
	item: "ruvo-md-item",
	marker: "ruvo-md-marker",
	check: "ruvo-md-check",
	table: "ruvo-md-table",
	row: "ruvo-md-row",
	cell: "ruvo-md-cell",
	rule: "ruvo-md-hr",
	image: "ruvo-md-image",
});
