// `ruvo/markdown` の解析。CommonMark 0.31 と GFM(表、打ち消し線、タスクリスト、URL の自動リンク、脚注)を
// 画面に依存しない木にする。手順は CommonMark の仕様書の付録(ブロックを組み立ててから行内を読む)に従う。
import { namedEntity } from "ruvo/markdown-entities";

/** 行内の要素。 */
export type MarkdownInline =
	| { type: "text"; value: string }
	| { type: "code"; value: string }
	| { type: "emphasis" | "strong" | "delete"; children: MarkdownInline[] }
	| { type: "link"; href: string; title: string; children: MarkdownInline[] }
	| { type: "image"; src: string; title: string; alt: string; width?: number; height?: number }
	| { type: "softbreak" }
	| { type: "break" }
	| { type: "html"; value: string }
	| { type: "footnote"; label: string; number: number };

/** 表の列の寄せ方。 */
export type MarkdownAlign = "left" | "center" | "right" | null;

/** リストの 1 項目。`checked` はタスクリストの項目だけにある。 */
export type MarkdownItem = { checked?: boolean; children: MarkdownBlock[] };

/** 段落などの一かたまり。 */
export type MarkdownBlock =
	| { type: "paragraph"; children: MarkdownInline[] }
	| { type: "heading"; level: number; children: MarkdownInline[] }
	| { type: "code_block"; lang: string; info: string; value: string }
	| { type: "blockquote"; children: MarkdownBlock[] }
	| { type: "list"; ordered: boolean; start: number; tight: boolean; items: MarkdownItem[] }
	| { type: "table"; align: MarkdownAlign[]; head: MarkdownInline[][]; rows: MarkdownInline[][][] }
	| { type: "thematic_break" }
	| { type: "html_block"; value: string }
	| { type: "details"; open: boolean; summary: MarkdownInline[]; children: MarkdownBlock[] };

/** 脚注の本文。本文で参照した順に並ぶ。 */
export type MarkdownFootnote = { label: string; number: number; children: MarkdownBlock[] };

export type MarkdownDocument = { children: MarkdownBlock[]; footnotes: MarkdownFootnote[] };

export type MarkdownOptions = {
	/** GFM の拡張を読むか。省略すると `true`。 */
	gfm?: boolean;
};

type Kind =
	| "document" | "quote" | "list" | "item" | "paragraph" | "heading" | "code" | "html"
	| "break" | "table" | "footnote";

type ListData = {
	ordered: boolean;
	start: number;
	bullet: string;
	delimiter: string;
	padding: number;
	offset: number;
};

/** 組み立て中のブロック。 */
type Node = {
	kind: Kind;
	parent: Node | null;
	children: Node[];
	open: boolean;
	text: string;
	line: number;
	end: number;
	level: number;
	fenceChar: string;
	fenceLength: number;
	fenceOffset: number;
	info: string;
	htmlType: number;
	list: ListData | null;
	tight: boolean;
	align: MarkdownAlign[];
	head: string[];
	rows: string[][];
	label: string;
};

type Reference = { href: string; title: string };

type State = {
	gfm: boolean;
	refs: Map<string, Reference>;
	footnotes: Map<string, Node>;
	used: MarkdownFootnote[];
};

const PUNCTUATION = "!\"#$%&'()*+,\\-./:;<=>?@\\[\\\\\\]^_`{|}~";
const ESCAPABLE = `[${PUNCTUATION}]`;
const ENTITY = "&(?:#[xX][0-9a-fA-F]{1,6}|#[0-9]{1,7}|[a-zA-Z][a-zA-Z0-9]{1,31});";
const TAG_NAME = "[A-Za-z][A-Za-z0-9-]*";
const ATTRIBUTE =
	"(?:\\s+[a-zA-Z_:][a-zA-Z0-9_.:-]*(?:\\s*=\\s*(?:[^\"'=<>`\\x00-\\x20]+|'[^']*'|\"[^\"]*\"))?)";
const OPEN_TAG = `<${TAG_NAME}${ATTRIBUTE}*\\s*/?>`;
const CLOSE_TAG = `</${TAG_NAME}\\s*>`;
const HTML_TAG = new RegExp(
	`^(?:${OPEN_TAG}|${CLOSE_TAG}|<!-->|<!--->|<!--[\\s\\S]*?-->|<\\?[\\s\\S]*?\\?>|<![A-Za-z][^>]*>|<!\\[CDATA\\[[\\s\\S]*?\\]\\]>)`,
);
const BLOCK_TAGS =
	"address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h1|h2|h3|h4|h5|h6|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul";
const HTML_OPEN = [
	/^<(?:script|pre|textarea|style)(?:\s|>|$)/i,
	/^<!--/,
	/^<\?/,
	/^<![A-Za-z]/,
	/^<!\[CDATA\[/,
	new RegExp(`^</?(?:${BLOCK_TAGS})(?:\\s|/?>|$)`, "i"),
	new RegExp(`^(?:${OPEN_TAG}|${CLOSE_TAG})\\s*$`),
];
const HTML_CLOSE = [/<\/(?:script|pre|textarea|style)>/i, /-->/, /\?>/, />/, /\]\]>/];

/** 参照の見出し語を、大文字と小文字、空白の違いをそろえた形にする。 */
function normalize(label: string): string {
	return label.trim().replace(/[ \t\r\n]+/g, " ").toLowerCase().toUpperCase();
}

/** `&amp;` などの文字参照を 1 つ読み替える。読めなければ元のまま。 */
function decodeEntity(entity: string): string {
	if (entity[1] !== "#") {
		return namedEntity(entity.slice(1, -1)) ?? entity;
	}

	const hex = entity[2] === "x" || entity[2] === "X";
	const code = parseInt(entity.slice(hex ? 3 : 2, -1), hex ? 16 : 10);

	return code === 0 || code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)
		? "�"
		: String.fromCodePoint(code);
}

/** 文字参照を読み替える。 */
export function decodeEntities(text: string): string {
	return text.replace(new RegExp(ENTITY, "g"), decodeEntity);
}

/** `\` の打ち消しと文字参照を読み替える。 */
function unescape(text: string): string {
	return text.replace(new RegExp(`\\\\(${ESCAPABLE})|${ENTITY}`, "g"), (all, escaped) =>
		escaped ?? decodeEntity(all),
	);
}

/** 空のブロックを作る。 */
function block(kind: Kind, line: number): Node {
	return {
		kind,
		parent: null,
		children: [],
		open: true,
		text: "",
		line,
		end: line,
		level: 0,
		fenceChar: "",
		fenceLength: 0,
		fenceOffset: 0,
		info: "",
		htmlType: 0,
		list: null,
		tight: true,
		align: [],
		head: [],
		rows: [],
		label: "",
	};
}

/** 表の 1 行を欄に分ける。`\|` は欄の中の `|`。 */
function cells(line: string): string[] {
	const out: string[] = [];
	let cell = "";
	let text = line.trim();

	if (text.startsWith("|")) {
		text = text.slice(1);
	}

	for (let i = 0; i < text.length; i++) {
		if (text[i] === "\\" && text[i + 1] === "|") {
			cell += "|";
			i++;
		} else if (text[i] === "|") {
			out.push(cell.trim());
			cell = "";
		} else {
			cell += text[i];
		}
	}

	// 行の終わりの `|` の後ろには欄がない。
	if (cell.trim() !== "" || out.length === 0) {
		out.push(cell.trim());
	}

	return out;
}

/** 表の見出しの下の行なら、列の寄せ方を返す。 */
function delimiterRow(line: string): MarkdownAlign[] | null {
	if (!/^\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/.test(line)) {
		return null;
	}

	return cells(line).map((cell) => {
		const left = cell.startsWith(":");
		const right = cell.endsWith(":");

		return left && right ? "center" : right ? "right" : left ? "left" : null;
	});
}

/** 行を 1 つずつ読んで、ブロックの木を作る。 */
class BlockParser {
	state: State;
	root = block("document", 1);
	tip: Node = this.root;
	oldTip: Node = this.root;
	matched: Node = this.root;
	line = "";
	number = 0;
	offset = 0;
	column = 0;
	next = 0;
	nextColumn = 0;
	indent = 0;
	blank = false;
	partialTab = false;
	allClosed = true;

	/** 共有する定義の表を受け取る。 */
	constructor(state: State) {
		this.state = state;
	}

	/** 次の空白でない文字の位置と字下げを調べる。 */
	findNext(): void {
		let i = this.offset;
		let columns = this.column;

		while (i < this.line.length) {
			if (this.line[i] === " ") {
				i++;
				columns++;
			} else if (this.line[i] === "\t") {
				i++;
				columns += 4 - (columns % 4);
			} else {
				break;
			}
		}

		this.blank = i >= this.line.length;
		this.next = i;
		this.nextColumn = columns;
		this.indent = columns - this.column;
	}

	/** 次の空白でない文字まで進む。 */
	skip(): void {
		this.offset = this.next;
		this.column = this.nextColumn;
		this.partialTab = false;
	}

	/** `count` 文字(`columns` なら桁)だけ進む。タブは途中で止まれる。 */
	advance(count: number, columns = false): void {
		while (count > 0 && this.offset < this.line.length) {
			if (this.line[this.offset] === "\t") {
				const width = 4 - (this.column % 4);

				if (columns) {
					this.partialTab = width > count;

					const step = Math.min(width, count);

					this.column += step;
					this.offset += this.partialTab ? 0 : 1;
					count -= step;
				} else {
					this.partialTab = false;
					this.column += width;
					this.offset++;
					count--;
				}
			} else {
				this.partialTab = false;
				this.offset++;
				this.column++;
				count--;
			}
		}
	}

	/** 今の行の残りを、開いているブロックに足す。 */
	addLine(): void {
		if (this.partialTab) {
			this.offset++;
			this.tip.text += " ".repeat(4 - (this.column % 4));
		}

		this.tip.text += `${this.line.slice(this.offset)}\n`;
		this.tip.end = this.number;
	}

	/** 子を足す。中に置けないブロックは先に閉じる。 */
	addChild(kind: Kind): Node {
		while (!canContain(this.tip.kind, kind)) {
			this.finalize(this.tip, this.number - 1);
		}

		const node = block(kind, this.number);

		node.parent = this.tip;
		this.tip.children.push(node);
		this.tip = node;

		return node;
	}

	/** 継続しなかったブロックを閉じる。 */
	closeUnmatched(): void {
		if (this.allClosed) {
			return;
		}

		while (this.oldTip !== this.matched) {
			const parent = this.oldTip.parent!;

			this.finalize(this.oldTip, this.number - 1);
			this.oldTip = parent;
		}

		this.allClosed = true;
	}

	/** ブロックを閉じて中身を確定する。 */
	finalize(node: Node, end: number): void {
		const above = node.parent!;

		node.open = false;
		node.end = Math.max(node.line, Math.min(node.end, end));

		if (node.kind === "paragraph") {
			if (this.references(node)) {
				above.children.splice(above.children.indexOf(node), 1);
			}
		} else if (node.kind === "code") {
			if (node.fenceChar) {
				const newline = node.text.indexOf("\n");

				node.info = unescape(node.text.slice(0, newline).trim());
				node.text = node.text.slice(newline + 1);
			} else {
				node.text = node.text.replace(/(\n[ \t]*)+$/, "\n");
			}
		} else if (node.kind === "html") {
			node.text = node.text.replace(/\n$/, "");
		} else if (node.kind === "list") {
			node.tight = isTight(node);
			node.end = node.children.length ? node.children[node.children.length - 1]!.end : node.end;
		} else if (node.kind === "item") {
			const last = node.children[node.children.length - 1];

			node.end = last ? last.end : node.line;
		}

		this.tip = above;
	}

	/** 段落の先頭にある `[名前]: URL` の定義を取り出す。文字が残らなければ `true`。 */
	references(node: Node): boolean {
		let used = 0;

		while (node.text[used] === "[") {
			const length = parseReference(node.text.slice(used), this.state.refs);

			if (!length) {
				break;
			}

			used += length;
		}

		if (used) {
			node.text = node.text.slice(used);
		}

		return /^[ \t\n]*$/.test(node.text);
	}

	/** 開いているブロックが今の行でも続くか。0 は続く、1 は続かない、2 は行を使い切った。 */
	continues(node: Node): 0 | 1 | 2 {
		switch (node.kind) {
			case "quote":
				if (this.indent >= 4 || this.line[this.next] !== ">") {
					return 1;
				}

				this.skip();
				this.advance(1);

				if (this.line[this.offset] === " " || this.line[this.offset] === "\t") {
					this.advance(1, true);
				}

				return 0;
			case "item": {
				const width = node.list!.offset + node.list!.padding;

				if (this.blank) {
					// 中身のない項目は、空行で終わる。
					if (node.children.length === 0) {
						return 1;
					}

					this.skip();
				} else if (this.indent >= width) {
					this.advance(width, true);
				} else {
					return 1;
				}

				return 0;
			}
			case "footnote":
				if (this.blank) {
					this.skip();
				} else if (this.indent >= 4) {
					this.advance(4, true);
				} else {
					return 1;
				}

				return 0;
			case "code":
				if (node.fenceChar) {
					const rest = this.line.slice(this.next);
					const close = /^(`{3,}|~{3,})[ \t]*$/.exec(rest);

					if (
						this.indent <= 3 &&
						close &&
						close[1]![0] === node.fenceChar &&
						close[1]!.length >= node.fenceLength
					) {
						node.end = this.number;
						this.finalize(node, this.number);

						return 2;
					}

					for (let i = node.fenceOffset; i > 0 && /[ \t]/.test(this.line[this.offset] ?? ""); i--) {
						this.advance(1, true);
					}

					return 0;
				}

				if (this.indent >= 4) {
					this.advance(4, true);
				} else if (this.blank) {
					this.skip();
				} else {
					return 1;
				}

				return 0;
			case "html":
				return this.blank && node.htmlType >= 6 ? 1 : 0;
			case "paragraph":
			case "table":
				return this.blank ? 1 : 0;
			case "heading":
			case "break":
				return 1;
			default:
				return 0;
		}
	}

	/** 新しいブロックが始まるかを調べる。0 はなし、1 は入れ物、2 は中身を持つブロック。 */
	start(container: Node): 0 | 1 | 2 {
		const indented = this.indent >= 4;
		const rest = this.line.slice(this.next);

		if (!indented) {
			if (rest[0] === ">") {
				this.skip();
				this.advance(1);

				if (this.line[this.offset] === " " || this.line[this.offset] === "\t") {
					this.advance(1, true);
				}

				this.closeUnmatched();
				this.addChild("quote");

				return 1;
			}

			const atx = /^#{1,6}(?:[ \t]+|$)/.exec(rest);

			if (atx) {
				this.skip();
				this.advance(atx[0].length);
				this.closeUnmatched();

				const heading = this.addChild("heading");

				heading.level = atx[0].trim().length;
				heading.text = this.line
					.slice(this.offset)
					.replace(/^[ \t]*#+[ \t]*$/, "")
					.replace(/[ \t]+#+[ \t]*$/, "");
				this.advance(this.line.length - this.offset);

				return 2;
			}

			const fence = /^(?:`{3,}(?!.*`)|~{3,})/.exec(rest);

			if (fence) {
				const offset = this.indent;

				this.closeUnmatched();

				const code = this.addChild("code");

				code.fenceChar = fence[0][0]!;
				code.fenceLength = fence[0].length;
				code.fenceOffset = offset;
				this.skip();
				this.advance(fence[0].length);

				return 2;
			}

			if (rest[0] === "<") {
				const lazy = container.kind === "paragraph" || (!this.allClosed && !this.blank && this.tip.kind === "paragraph");

				for (let type = 0; type < 7; type++) {
					if (HTML_OPEN[type]!.test(rest) && (type < 6 || !lazy)) {
						this.closeUnmatched();
						this.addChild("html").htmlType = type + 1;

						return 2;
					}
				}
			}

			if (this.state.gfm && container.kind === "paragraph" && this.startTable(container, rest)) {
				return 2;
			}

			const setext = container.kind === "paragraph" && /^(?:=+|-+)[ \t]*$/.exec(rest);

			if (setext) {
				this.closeUnmatched();
				// 定義だけの段落は見出しにならず、この行はその段落の文字になる。
				if (!this.references(container)) {
					container.kind = "heading";
					container.level = setext[0][0] === "=" ? 1 : 2;
					container.end = this.number;
					this.tip = container;
					this.advance(this.line.length - this.offset);

					return 2;
				}
			}

			if (/^(?:(?:\*[ \t]*){3,}|(?:_[ \t]*){3,}|(?:-[ \t]*){3,})$/.test(rest)) {
				this.closeUnmatched();
				this.addChild("break");
				this.advance(this.line.length - this.offset);

				return 2;
			}

			if (this.state.gfm) {
				const note = /^\[\^([^\]\s]{1,200})\]:[ \t]*/.exec(rest);

				if (note && (container.kind === "document" || container.kind === "footnote")) {
					this.skip();
					this.advance(note[0].length);
					this.closeUnmatched();

					const footnote = this.addChild("footnote");

					footnote.label = normalize(note[1]!);

					if (!this.state.footnotes.has(footnote.label)) {
						this.state.footnotes.set(footnote.label, footnote);
					}

					return 1;
				}
			}
		}

		if (!indented || container.kind === "list") {
			const data = this.listMarker(container);

			if (data) {
				this.closeUnmatched();

				if (this.tip.kind !== "list" || !sameList(container.list, data)) {
					const list = this.addChild("list");

					list.list = data;
				}

				this.addChild("item").list = data;

				return 1;
			}
		}

		if (indented && this.tip.kind !== "paragraph" && !this.blank) {
			this.advance(4, true);
			this.closeUnmatched();
			this.addChild("code");

			return 2;
		}

		return 0;
	}

	/** 段落の最後の行が見出しになる表を始める。 */
	startTable(container: Node, rest: string): boolean {
		const align = delimiterRow(rest.trimEnd());

		if (!align) {
			return false;
		}

		const lines = container.text.slice(0, -1).split("\n");
		const header = lines[lines.length - 1]!;
		const head = cells(header);

		// `---` だけの行は、`|` がなければ setext の見出し。
		if (head.length !== align.length || (!header.includes("|") && !rest.includes("|"))) {
			return false;
		}

		this.closeUnmatched();

		let table: Node;

		if (lines.length > 1) {
			container.text = `${lines.slice(0, -1).join("\n")}\n`;
			this.finalize(container, this.number - 2);
			table = this.addChild("table");
		} else {
			table = container;
			table.kind = "table";
			table.text = "";
			this.tip = table;
		}

		table.align = align;
		table.head = head;
		this.advance(this.line.length - this.offset);

		return true;
	}

	/** リストの項目の印を読む。 */
	listMarker(container: Node): ListData | null {
		if (this.indent >= 4) {
			return null;
		}

		const rest = this.line.slice(this.next);
		const bullet = /^[*+-]/.exec(rest);
		const ordered = bullet ? null : /^(\d{1,9})([.)])/.exec(rest);
		const match = bullet ?? ordered;
		const interrupts = container.kind === "paragraph";

		if (!match || (ordered && interrupts && ordered[1] !== "1")) {
			return null;
		}

		const after = this.line[this.next + match[0].length];

		if (after !== undefined && after !== " " && after !== "\t") {
			return null;
		}

		// 段落の途中では、中身のない項目は始まらない。
		if (interrupts && !/[^ \t]/.test(this.line.slice(this.next + match[0].length))) {
			return null;
		}

		const data: ListData = {
			ordered: !!ordered,
			start: ordered ? Number(ordered[1]) : 1,
			bullet: bullet ? bullet[0] : "",
			delimiter: ordered ? ordered[2]! : "",
			padding: 0,
			offset: this.indent,
		};

		this.skip();
		this.advance(match[0].length, true);

		const column = this.column;
		const offset = this.offset;

		do {
			this.advance(1, true);
		} while (this.column - column < 5 && /[ \t]/.test(this.line[this.offset] ?? ""));

		const empty = this.line[this.offset] === undefined;
		const spaces = this.column - column;

		if (spaces >= 5 || spaces < 1 || empty) {
			data.padding = match[0].length + 1;
			this.column = column;
			this.offset = offset;
			this.partialTab = false;

			if (/[ \t]/.test(this.line[this.offset] ?? "")) {
				this.advance(1, true);
			}
		} else {
			data.padding = match[0].length + spaces;
		}

		return data;
	}

	/** 1 行を読み込む。 */
	read(line: string): void {
		let container = this.root;

		this.oldTip = this.tip;
		this.offset = 0;
		this.column = 0;
		this.blank = false;
		this.partialTab = false;
		this.number++;
		this.line = line;

		for (;;) {
			const child = container.children[container.children.length - 1];

			if (!child || !child.open) {
				break;
			}

			this.findNext();

			const result = this.continues(child);

			if (result === 2) {
				return;
			}

			if (result === 1) {
				break;
			}

			container = child;

			// 引用は、中身のない `>` の行まで続く。
			if (child.kind === "quote") {
				child.end = this.number;
			}
		}

		this.allClosed = container === this.oldTip;
		this.matched = container;

		let leaf = container.kind === "code" || container.kind === "html";

		while (!leaf) {
			this.findNext();

			const result = this.start(container);

			if (!result) {
				this.skip();

				break;
			}

			container = this.tip;
			leaf = result === 2;

			// 表と見出しの開始の行は、使い切っている。
			if (leaf && (container.kind === "table" || container.kind === "break" || container.kind === "heading")) {
				return;
			}
		}

		if (!this.allClosed && !this.blank && this.tip.kind === "paragraph") {
			// 続きの行の字下げや `>` がなくても、段落は続く。
			this.addLine();

			return;
		}

		this.closeUnmatched();

		const kind = container.kind;

		if (kind === "code" || kind === "html") {
			this.addLine();

			if (kind === "html" && container.htmlType <= 5 && HTML_CLOSE[container.htmlType - 1]!.test(this.line.slice(this.offset))) {
				this.finalize(container, this.number);
			}
		} else if (kind === "paragraph") {
			this.addLine();
		} else if (kind === "table") {
			const row = cells(this.line.slice(this.offset));

			container.rows.push(container.align.map((_, i) => row[i] ?? ""));
			container.end = this.number;
		} else if (this.offset < this.line.length && !this.blank) {
			this.addChild("paragraph");
			this.skip();
			this.addLine();
		}
	}

	/** すべての行を読んで、木を返す。 */
	parse(source: string): Node {
		const lines = source.replace(/\0/g, "�").split(/\r\n|\n|\r/);

		if (lines.length > 1 && lines[lines.length - 1] === "") {
			lines.pop();
		}

		for (const line of lines) {
			this.read(line);
		}

		while (this.tip !== this.root) {
			this.finalize(this.tip, lines.length);
		}

		return this.root;
	}
}

/** 親の中に置けるブロックか。 */
function canContain(parent: Kind, child: Kind): boolean {
	if (parent === "list") {
		return child === "item";
	}

	return (parent === "document" || parent === "quote" || parent === "item" || parent === "footnote") && child !== "item";
}

/** 同じリストに並ぶ項目か。 */
function sameList(a: ListData | null, b: ListData): boolean {
	return !!a && a.ordered === b.ordered && a.delimiter === b.delimiter && a.bullet === b.bullet;
}

/** 項目の間にも中にも空行がなければ、詰めて表示する。 */
function isTight(list: Node): boolean {
	const items = list.children;

	return items.every((item, i) => {
		const lastItem = i === items.length - 1;

		if (!lastItem && items[i + 1]!.line > item.end + 1) {
			return false;
		}

		return item.children.every((child, j) => {
			const next = item.children[j + 1];

			return !next || next.line <= child.end + 1;
		});
	});
}

/** 行内の URL(`<...>` か裸の形)を読む。 */
function destination(text: string, from: number): [string, number] | null {
	const angled = /^<(?:[^<>\n\\\x00]|\\.)*>/.exec(text.slice(from));

	if (angled) {
		return [unescape(angled[0].slice(1, -1)), from + angled[0].length];
	}

	if (text[from] === "<") {
		return null;
	}

	let i = from;
	let depth = 0;

	while (i < text.length) {
		const char = text[i]!;

		if (char === "\\" && new RegExp(ESCAPABLE).test(text[i + 1] ?? "")) {
			i += 2;

			continue;
		}

		if (char === "(") {
			if (++depth > 32) {
				return null;
			}
		} else if (char === ")") {
			if (depth === 0) {
				break;
			}

			depth--;
		} else if (char <= " ") {
			break;
		}

		i++;
	}

	if ((i === from && text[i] !== ")") || depth !== 0) {
		return null;
	}

	return [unescape(text.slice(from, i)), i];
}

const TITLE = /^(?:"(?:\\[\s\S]|[^\\"\x00])*"|'(?:\\[\s\S]|[^\\'\x00])*'|\((?:\\[\s\S]|[^\\()\x00])*\))/;
const LABEL = /^\[(?:[^\\[\]]|\\[\s\S]){0,999}\]/;

/** 空白と改行(1 回まで)を読み飛ばした位置。 */
function spnl(text: string, from: number): number {
	return from + /^[ \t]*(?:\n[ \t]*)?/.exec(text.slice(from))![0].length;
}

/** 参照の定義を 1 つ読み、使った長さを返す。定義でなければ 0。 */
function parseReference(text: string, refs: Map<string, Reference>): number {
	const label = LABEL.exec(text);

	if (!label || text[label[0].length] !== ":") {
		return 0;
	}

	const name = normalize(label[0].slice(1, -1));
	const target = destination(text, spnl(text, label[0].length + 1));

	if (!name || !target) {
		return 0;
	}

	let [href, end] = target;
	let title = "";
	const before = spnl(text, end);
	const quoted = before > end ? TITLE.exec(text.slice(before)) : null;
	const rest = /^[ \t]*(?:\n|$)/;

	if (quoted && rest.test(text.slice(before + quoted[0].length))) {
		title = unescape(quoted[0].slice(1, -1));
		end = before + quoted[0].length;
	}

	const tail = rest.exec(text.slice(end));

	if (!tail) {
		return 0;
	}

	if (!refs.has(name)) {
		refs.set(name, { href, title });
	}

	return end + tail[0].length;
}

/** 行内を読む間の、つなぎ替えられる要素。 */
type Item = { node: MarkdownInline; prev: Item | null; next: Item | null };

type Delimiter = {
	char: string;
	count: number;
	length: number;
	item: Item;
	prev: Delimiter | null;
	next: Delimiter | null;
	open: boolean;
	close: boolean;
};

type Bracket = {
	item: Item;
	prev: Bracket | null;
	delimiter: Delimiter | null;
	index: number;
	image: boolean;
	active: boolean;
	after: boolean;
};

const WHITESPACE = /^[\s\u00a0\u1680\u2000-\u200a\u202f\u205f\u3000]/u;
const SYMBOL = /^[\p{P}\p{S}]/u;

/** 段落や見出しの文字列を、行内の要素にする。 */
class InlineParser {
	state: State;
	text = "";
	pos = 0;
	head: Item = { node: { type: "text", value: "" }, prev: null, next: null };
	tail: Item = this.head;
	delimiters: Delimiter | null = null;
	brackets: Bracket | null = null;

	/** 定義の表を受け取る。 */
	constructor(state: State) {
		this.state = state;
	}

	/** 要素を末尾に足す。 */
	push(node: MarkdownInline): Item {
		const item: Item = { node, prev: this.tail, next: null };

		this.tail.next = item;
		this.tail = item;

		return item;
	}

	/** 文字を足す。 */
	plain(value: string): Item {
		return this.push({ type: "text", value });
	}

	/** 要素を列から外す。 */
	remove(item: Item): void {
		item.prev!.next = item.next;

		if (item.next) {
			item.next.prev = item.prev;
		} else {
			this.tail = item.prev!;
		}
	}

	/** 全体を読む。 */
	parse(text: string): MarkdownInline[] {
		this.text = text;
		this.pos = 0;
		this.head.next = null;
		this.tail = this.head;
		this.delimiters = null;
		this.brackets = null;

		while (this.pos < this.text.length) {
			this.step();
		}

		this.emphasis(null);

		const out: MarkdownInline[] = [];

		for (let item = (this.head as Item).next; item; item = item.next) {
			out.push(item.node);
		}

		return merge(out);
	}

	/** 正規表現が今の位置に合えば読み進める。 */
	match(pattern: RegExp): string | null {
		pattern.lastIndex = this.pos;

		const found = pattern.exec(this.text);

		if (!found) {
			return null;
		}

		this.pos += found[0].length;

		return found[0];
	}

	/** 今の位置の 1 要素を読む。 */
	step(): void {
		const char = this.text[this.pos]!;

		if (char === "\n") {
			this.newline();
		} else if (char === "\\") {
			const next = this.text[this.pos + 1] ?? "";

			this.pos += 2;

			if (next === "\n") {
				this.push({ type: "break" });
				this.match(/ */y);
			} else if (next && new RegExp(ESCAPABLE).test(next)) {
				this.plain(next);
			} else {
				this.pos--;
				this.plain("\\");
			}
		} else if (char === "`") {
			this.code();
		} else if (char === "*" || char === "_" || (char === "~" && this.state.gfm)) {
			this.delimiter(char);
		} else if (char === "[") {
			this.pos++;
			this.bracket(this.plain("["), false);
		} else if (char === "!" && this.text[this.pos + 1] === "[") {
			this.pos += 2;
			this.bracket(this.plain("!["), true);
		} else if (char === "]") {
			this.closeBracket();
		} else if (char === "<") {
			this.angle();
		} else if (char === "&") {
			const entity = this.match(new RegExp(ENTITY, "y"));

			if (entity) {
				this.plain(decodeEntity(entity));
			} else {
				this.pos++;
				this.plain("&");
			}
		} else {
			const run = this.match(/[^\n\\`*_~[\]!<&]+/y) ?? this.text[this.pos++]!;

			this.plain(run);
		}
	}

	/** 改行。直前の空白が 2 つ以上なら強制改行。 */
	newline(): void {
		this.pos++;

		const last = this.tail.node;
		let hard = false;

		if (last.type === "text" && last.value.endsWith(" ")) {
			hard = last.value.endsWith("  ");
			last.value = last.value.replace(/ +$/, "");
		}

		this.push({ type: hard ? "break" : "softbreak" });
		this.match(/ */y);
	}

	/** バッククォートで囲んだコード。 */
	code(): void {
		const ticks = this.match(/`+/y)!;
		const start = this.pos;
		const pattern = /`+/g;

		pattern.lastIndex = start;

		for (let found = pattern.exec(this.text); found; found = pattern.exec(this.text)) {
			if (found[0] === ticks) {
				let value = this.text.slice(start, found.index).replace(/\n/g, " ");

				if (/[^ ]/.test(value) && value.startsWith(" ") && value.endsWith(" ")) {
					value = value.slice(1, -1);
				}

				this.push({ type: "code", value });
				this.pos = found.index + ticks.length;

				return;
			}
		}

		this.plain(ticks);
	}

	/** `<` から始まる自動リンクか HTML。 */
	angle(): void {
		const email = this.match(/<([a-zA-Z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*)>/y);
		const uri = email ? null : this.match(/<[A-Za-z][A-Za-z0-9.+-]{1,31}:[^<>\x00-\x20]*>/y);
		const found = email ?? uri;

		if (found) {
			const label = found.slice(1, -1);

			this.push({ type: "link", href: email ? `mailto:${label}` : label, title: "", children: [{ type: "text", value: label }] });

			return;
		}

		const tag = HTML_TAG.exec(this.text.slice(this.pos));

		if (tag) {
			this.pos += tag[0].length;
			this.push({ type: "html", value: tag[0] });
		} else {
			this.pos++;
			this.plain("<");
		}
	}

	/** 強調や打ち消し線の記号の並び。 */
	delimiter(char: string): void {
		const start = this.pos;

		while (this.text[this.pos] === char) {
			this.pos++;
		}

		const count = this.pos - start;
		const before = start === 0 ? "\n" : [...this.text.slice(Math.max(0, start - 2), start)].pop()!;
		const after = this.pos < this.text.length ? String.fromCodePoint(this.text.codePointAt(this.pos)!) : "\n";
		const spaceBefore = WHITESPACE.test(before);
		const spaceAfter = WHITESPACE.test(after);
		const symbolBefore = SYMBOL.test(before);
		const symbolAfter = SYMBOL.test(after);
		const left = !spaceAfter && (!symbolAfter || spaceBefore || symbolBefore);
		const right = !spaceBefore && (!symbolBefore || spaceAfter || symbolAfter);
		const item = this.plain(this.text.slice(start, this.pos));

		// 打ち消し線は `~` か `~~` だけ。
		if (char === "~" && count > 2) {
			return;
		}

		const open = char === "_" ? left && (!right || symbolBefore) : left;
		const close = char === "_" ? right && (!left || symbolAfter) : right;

		if (open || close) {
			const delimiter: Delimiter = { char, count, length: count, item, prev: this.delimiters, next: null, open, close };

			if (this.delimiters) {
				this.delimiters.next = delimiter;
			}

			this.delimiters = delimiter;
		}
	}

	/** 使い終えた記号を外す。 */
	drop(delimiter: Delimiter): void {
		if (delimiter.prev) {
			delimiter.prev.next = delimiter.next;
		}

		if (delimiter.next) {
			delimiter.next.prev = delimiter.prev;
		} else {
			this.delimiters = delimiter.prev;
		}
	}

	/** 開きと閉じの記号を組にして、強調にする。 */
	emphasis(bottom: Delimiter | null): void {
		const floor = new Map<string, Delimiter | null>();
		let closer = this.delimiters;

		while (closer && closer.prev !== bottom) {
			closer = closer.prev;
		}

		while (closer) {
			if (!closer.close) {
				closer = closer.next;

				continue;
			}

			const key = `${closer.char}${closer.open}${closer.length % 3}`;
			const limit = floor.has(key) ? floor.get(key)! : bottom;
			let opener = closer.prev;
			let found = false;

			while (opener && opener !== bottom && opener !== limit) {
				const odd = (closer.open || opener.close) && closer.length % 3 !== 0 && (opener.length + closer.length) % 3 === 0;
				const fits = closer.char === "~" ? opener.length === closer.length : !odd;

				if (opener.char === closer.char && opener.open && fits) {
					found = true;

					break;
				}

				opener = opener.prev;
			}

			if (!found) {
				floor.set(key, closer.prev);

				const next: Delimiter | null = closer.next;

				if (!closer.open) {
					this.drop(closer);
				}

				closer = next;

				continue;
			}

			const open = opener!;
			const strike = closer.char === "~";
			const use = strike ? closer.count : closer.count >= 2 && open.count >= 2 ? 2 : 1;
			const node = { type: strike ? "delete" : use === 2 ? "strong" : "emphasis", children: [] as MarkdownInline[] } as const;
			const first = open.item;
			const last = closer.item;

			open.count -= use;
			closer.count -= use;
			(first.node as { value: string }).value = closer.char.repeat(open.count);
			(last.node as { value: string }).value = closer.char.repeat(closer.count);

			for (let item = first.next; item && item !== last; item = item.next) {
				node.children.push(item.node);
			}

			const wrapped: Item = { node, prev: first, next: last };

			first.next = wrapped;
			last.prev = wrapped;

			// 間の記号は、もう組にならない。
			open.next = closer;
			closer.prev = open;

			if (open.count === 0) {
				this.remove(first);
				this.drop(open);
			}

			if (closer.count === 0) {
				const next: Delimiter | null = closer.next;

				this.remove(last);
				this.drop(closer);
				closer = next;
			}
		}

		while (this.delimiters && this.delimiters !== bottom) {
			this.drop(this.delimiters);
		}
	}

	/** `[` か `![` を覚える。 */
	bracket(item: Item, image: boolean): void {
		if (this.brackets) {
			this.brackets.after = true;
		}

		this.brackets = { item, prev: this.brackets, delimiter: this.delimiters, index: this.pos, image, active: true, after: false };
	}

	/** `]` を読み、リンク、画像、脚注にする。 */
	closeBracket(): void {
		const start = ++this.pos;
		const opener = this.brackets;

		if (!opener) {
			this.plain("]");

			return;
		}

		if (!opener.active) {
			this.plain("]");
			this.brackets = opener.prev;

			return;
		}

		let target: Reference | null = null;

		if (this.text[this.pos] === "(") {
			const found = destination(this.text, spnl(this.text, this.pos + 1));

			if (found) {
				const [href, end] = found;
				let at = spnl(this.text, end);
				const quoted = at > end ? TITLE.exec(this.text.slice(at)) : null;
				let title = "";

				if (quoted) {
					title = unescape(quoted[0].slice(1, -1));
					at = spnl(this.text, at + quoted[0].length);
				}

				if (this.text[at] === ")") {
					this.pos = at + 1;
					target = { href, title };
				}
			}
		}

		if (!target) {
			const label = LABEL.exec(this.text.slice(start));
			let name = "";

			if (label && label[0].length > 2) {
				name = label[0].slice(1, -1);
			} else if (!opener.after) {
				name = this.text.slice(opener.index, start - 1);
			}

			const found = name ? this.state.refs.get(normalize(name)) : undefined;

			if (found) {
				target = found;
				this.pos = start + (label ? label[0].length : 0);
			}
		}

		if (!target) {
			this.brackets = opener.prev;
			this.pos = start;

			if (!this.footnote(opener)) {
				this.plain("]");
			}

			return;
		}

		this.emphasis(opener.delimiter);

		const children: MarkdownInline[] = [];

		for (let item = opener.item.next; item; item = item.next) {
			children.push(item.node);
		}

		this.tail = opener.item.prev!;
		this.tail.next = null;

		if (opener.image) {
			this.push({ type: "image", src: target.href, title: target.title, alt: plainText(children) });
		} else {
			this.push({ type: "link", href: target.href, title: target.title, children: merge(children) });
		}

		this.brackets = opener.prev;

		// リンクの中にリンクは作れない。
		if (!opener.image) {
			for (let bracket = this.brackets; bracket; bracket = bracket.prev) {
				if (!bracket.image) {
					bracket.active = false;
				}
			}
		}
	}

	/** `[^名前]` が定義のある脚注なら、番号を付ける。 */
	footnote(opener: Bracket): boolean {
		const inside = this.text.slice(opener.index, this.pos - 1);

		if (!this.state.gfm || inside[0] !== "^" || inside.length < 2) {
			return false;
		}

		const label = normalize(inside.slice(1));

		if (!this.state.footnotes.has(label)) {
			return false;
		}

		let note = this.state.used.find((entry) => entry.label === label);

		if (!note) {
			note = { label, number: this.state.used.length + 1, children: [] };
			this.state.used.push(note);
		}

		// `![^1]` の `!` は文字として残す。
		while (this.delimiters && this.delimiters !== opener.delimiter) {
			this.drop(this.delimiters);
		}

		this.tail = opener.item.prev!;
		this.tail.next = null;

		if (opener.image) {
			this.plain("!");
		}

		this.push({ type: "footnote", label, number: note.number });

		return true;
	}
}

/** 隣り合う文字をまとめ、空の文字を除く。 */
function merge(nodes: MarkdownInline[]): MarkdownInline[] {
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
function linkify(nodes: MarkdownInline[]): MarkdownInline[] {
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

/** 文字列の行内の書式を読む。 */
function inlines(text: string, state: State): MarkdownInline[] {
	const nodes = new InlineParser(state).parse(text.replace(/^[ \t\n]+|[ \t\n]+$/g, ""));

	return state.gfm ? linkify(nodes) : nodes;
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
				const items = node.children.map((item): MarkdownItem => {
					const first = item.children[0];
					const task = state.gfm && first?.kind === "paragraph" ? /^[ \t]*\[([ xX])\](?=[ \t\n]+\S)/.exec(first.text) : null;

					if (task) {
						first!.text = first!.text.slice(task[0].length);
					}

					const children = convert(item.children, state);

					return task ? { checked: task[1] !== " ", children } : { children };
				});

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
