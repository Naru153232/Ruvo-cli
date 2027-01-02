// ブロックの読み取り位置と、段落やリストの確定まで保持する木を管理する。
import { parseReference, unescape } from "ruvo/markdown-syntax";
import type { Kind, MarkdownAlign, Node, State } from "ruvo/markdown-syntax";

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
export function cells(line: string): string[] {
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
export function delimiterRow(line: string): MarkdownAlign[] | null {
	if (!/^\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/.test(line)) {
		return null;
	}

	return cells(line).map((cell) => {
		const left = cell.startsWith(":");
		const right = cell.endsWith(":");

		return left && right ? "center" : right ? "right" : left ? "left" : null;
	});
}

/** 開いているブロックと、行の中の位置を保持する。 */
export class BlockState {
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
}

/** 親の中に置けるブロックか。 */
function canContain(parent: Kind, child: Kind): boolean {
	if (parent === "list") {
		return child === "item";
	}

	return (parent === "document" || parent === "quote" || parent === "item" || parent === "footnote") && child !== "item";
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
