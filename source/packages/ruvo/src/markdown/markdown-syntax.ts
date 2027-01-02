// ブロックと行内で共有する構文、文字参照、リンクの定義と解析中の型。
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

export type Kind =
	| "document" | "quote" | "list" | "item" | "paragraph" | "heading" | "code" | "html"
	| "break" | "table" | "footnote";

export type ListData = {
	ordered: boolean;
	start: number;
	bullet: string;
	delimiter: string;
	padding: number;
	offset: number;
};

/** 組み立て中のブロック。 */
export type Node = {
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

export type Reference = { href: string; title: string };

export type State = {
	gfm: boolean;
	refs: Map<string, Reference>;
	footnotes: Map<string, Node>;
	used: MarkdownFootnote[];
};

const PUNCTUATION = "!\"#$%&'()*+,\\-./:;<=>?@\\[\\\\\\]^_`{|}~";
export const ESCAPABLE = `[${PUNCTUATION}]`;
export const ENTITY = "&(?:#[xX][0-9a-fA-F]{1,6}|#[0-9]{1,7}|[a-zA-Z][a-zA-Z0-9]{1,31});";
const TAG_NAME = "[A-Za-z][A-Za-z0-9-]*";
const ATTRIBUTE =
	"(?:\\s+[a-zA-Z_:][a-zA-Z0-9_.:-]*(?:\\s*=\\s*(?:[^\"'=<>`\\x00-\\x20]+|'[^']*'|\"[^\"]*\"))?)";
const OPEN_TAG = `<${TAG_NAME}${ATTRIBUTE}*\\s*/?>`;
const CLOSE_TAG = `</${TAG_NAME}\\s*>`;
export const HTML_TAG = new RegExp(
	`^(?:${OPEN_TAG}|${CLOSE_TAG}|<!-->|<!--->|<!--[\\s\\S]*?-->|<\\?[\\s\\S]*?\\?>|<![A-Za-z][^>]*>|<!\\[CDATA\\[[\\s\\S]*?\\]\\]>)`,
);
const BLOCK_TAGS =
	"address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h1|h2|h3|h4|h5|h6|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul";
export const HTML_OPEN = [
	/^<(?:script|pre|textarea|style)(?:\s|>|$)/i,
	/^<!--/,
	/^<\?/,
	/^<![A-Za-z]/,
	/^<!\[CDATA\[/,
	new RegExp(`^</?(?:${BLOCK_TAGS})(?:\\s|/?>|$)`, "i"),
	new RegExp(`^(?:${OPEN_TAG}|${CLOSE_TAG})\\s*$`),
];
export const HTML_CLOSE = [/<\/(?:script|pre|textarea|style)>/i, /-->/, /\?>/, />/, /\]\]>/];

/** 参照の見出し語を、大文字と小文字、空白の違いをそろえた形にする。 */
export function normalize(label: string): string {
	return label.trim().replace(/[ \t\r\n]+/g, " ").toLowerCase().toUpperCase();
}

/** `&amp;` などの文字参照を 1 つ読み替える。読めなければ元のまま。 */
export function decodeEntity(entity: string): string {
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
export function unescape(text: string): string {
	return text.replace(new RegExp(`\\\\(${ESCAPABLE})|${ENTITY}`, "g"), (all, escaped) =>
		escaped ?? decodeEntity(all),
	);
}

/** 行内の URL(`<...>` か裸の形)を読む。 */
export function destination(text: string, from: number): [string, number] | null {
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

export const TITLE = /^(?:"(?:\\[\s\S]|[^\\"\x00])*"|'(?:\\[\s\S]|[^\\'\x00])*'|\((?:\\[\s\S]|[^\\()\x00])*\))/;
export const LABEL = /^\[(?:[^\\[\]]|\\[\s\S]){0,999}\]/;

/** 空白と改行(1 回まで)を読み飛ばした位置。 */
export function spnl(text: string, from: number): number {
	return from + /^[ \t]*(?:\n[ \t]*)?/.exec(text.slice(from))![0].length;
}

/** 参照の定義を 1 つ読み、使った長さを返す。定義でなければ 0。 */
export function parseReference(text: string, refs: Map<string, Reference>): number {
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
