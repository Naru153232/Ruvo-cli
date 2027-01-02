// 行頭の記号や字下げを読み、新しく始まるブロックを判定する。
import { cells, delimiterRow } from "ruvo/markdown-block-state";
import type { BlockState } from "ruvo/markdown-block-state";
import { HTML_OPEN, normalize } from "ruvo/markdown-syntax";
import type { ListData, Node } from "ruvo/markdown-syntax";

/** 新しいブロックが始まるかを調べる。0 はなし、1 は入れ物、2 は中身を持つブロック。 */
export function startBlock(reader: BlockState, container: Node): 0 | 1 | 2 {
	const indented = reader.indent >= 4;
	const rest = reader.line.slice(reader.next);

	if (!indented) {
		const marker = startMarker(reader, rest);

		if (marker) {
			return marker;
		}

		if (startContent(reader, container, rest)) {
			return 2;
		}

		if (reader.state.gfm) {
			const note = /^\[\^([^\]\s]{1,200})\]:[ \t]*/.exec(rest);

			if (note && (container.kind === "document" || container.kind === "footnote")) {
				reader.skip();
				reader.advance(note[0].length);
				reader.closeUnmatched();

				const footnote = reader.addChild("footnote");

				footnote.label = normalize(note[1]!);

				if (!reader.state.footnotes.has(footnote.label)) {
					reader.state.footnotes.set(footnote.label, footnote);
				}

				return 1;
			}
		}
	}

	if (!indented || container.kind === "list") {
		const data = listMarker(reader, container);

		if (data) {
			reader.closeUnmatched();

			if (reader.tip.kind !== "list" || !sameList(container.list, data)) {
				const list = reader.addChild("list");

				list.list = data;
			}

			reader.addChild("item").list = data;

			return 1;
		}
	}

	if (indented && reader.tip.kind !== "paragraph" && !reader.blank) {
		reader.advance(4, true);
		reader.closeUnmatched();
		reader.addChild("code");

		return 2;
	}

	return 0;
}

/** 引用、行頭の # による見出し、囲みコードを読む。 */
function startMarker(reader: BlockState, rest: string): 0 | 1 | 2 {
	if (rest[0] === ">") {
		reader.skip();
		reader.advance(1);

		if (reader.line[reader.offset] === " " || reader.line[reader.offset] === "\t") {
			reader.advance(1, true);
		}

		reader.closeUnmatched();
		reader.addChild("quote");

		return 1;
	}

	const atx = /^#{1,6}(?:[ \t]+|$)/.exec(rest);

	if (atx) {
		reader.skip();
		reader.advance(atx[0].length);
		reader.closeUnmatched();

		const heading = reader.addChild("heading");

		heading.level = atx[0].trim().length;
		heading.text = reader.line
			.slice(reader.offset)
			.replace(/^[ \t]*#+[ \t]*$/, "")
			.replace(/[ \t]+#+[ \t]*$/, "");
		reader.advance(reader.line.length - reader.offset);

		return 2;
	}

	const fence = /^(?:`{3,}(?!.*`)|~{3,})/.exec(rest);

	if (fence) {
		const offset = reader.indent;

		reader.closeUnmatched();

		const code = reader.addChild("code");

		code.fenceChar = fence[0][0]!;
		code.fenceLength = fence[0].length;
		code.fenceOffset = offset;
		reader.skip();
		reader.advance(fence[0].length);

		return 2;
	}

	return 0;
}

/** HTML、表、下線式の見出し、区切りのいずれかを開始したか。 */
function startContent(reader: BlockState, container: Node, rest: string): boolean {
	if (rest[0] === "<") {
		const lazy = container.kind === "paragraph" ||
			(!reader.allClosed && !reader.blank && reader.tip.kind === "paragraph");

		for (let type = 0; type < 7; type++) {
			if (HTML_OPEN[type]!.test(rest) && (type < 6 || !lazy)) {
				reader.closeUnmatched();
				reader.addChild("html").htmlType = type + 1;

				return true;
			}
		}
	}

	if (reader.state.gfm && container.kind === "paragraph" && startTable(reader, container, rest)) {
		return true;
	}

	const setext = container.kind === "paragraph" && /^(?:=+|-+)[ \t]*$/.exec(rest);

	if (setext) {
		reader.closeUnmatched();
		// 定義だけの段落は見出しにならず、この行はその段落の文字になる。
		if (!reader.references(container)) {
			container.kind = "heading";
			container.level = setext[0][0] === "=" ? 1 : 2;
			container.end = reader.number;
			reader.tip = container;
			reader.advance(reader.line.length - reader.offset);

			return true;
		}
	}

	if (/^(?:(?:\*[ \t]*){3,}|(?:_[ \t]*){3,}|(?:-[ \t]*){3,})$/.test(rest)) {
		reader.closeUnmatched();
		reader.addChild("break");
		reader.advance(reader.line.length - reader.offset);

		return true;
	}

	return false;
}

/** 段落の最後の行が見出しになる表を始める。 */
function startTable(reader: BlockState, container: Node, rest: string): boolean {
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

	reader.closeUnmatched();

	let table: Node;

	if (lines.length > 1) {
		container.text = `${lines.slice(0, -1).join("\n")}\n`;
		reader.finalize(container, reader.number - 2);
		table = reader.addChild("table");
	} else {
		table = container;
		table.kind = "table";
		table.text = "";
		reader.tip = table;
	}

	table.align = align;
	table.head = head;
	reader.advance(reader.line.length - reader.offset);

	return true;
}

/** リストの項目の印を読む。 */
function listMarker(reader: BlockState, container: Node): ListData | null {
	if (reader.indent >= 4) {
		return null;
	}

	const rest = reader.line.slice(reader.next);
	const bullet = /^[*+-]/.exec(rest);
	const ordered = bullet ? null : /^(\d{1,9})([.)])/.exec(rest);
	const match = bullet ?? ordered;
	const interrupts = container.kind === "paragraph";

	if (!match || (ordered && interrupts && ordered[1] !== "1")) {
		return null;
	}

	const after = reader.line[reader.next + match[0].length];

	if (after !== undefined && after !== " " && after !== "\t") {
		return null;
	}

	// 段落の途中では、中身のない項目は始まらない。
	if (interrupts && !/[^ \t]/.test(reader.line.slice(reader.next + match[0].length))) {
		return null;
	}

	const data: ListData = {
		ordered: !!ordered,
		start: ordered ? Number(ordered[1]) : 1,
		bullet: bullet ? bullet[0] : "",
		delimiter: ordered ? ordered[2]! : "",
		padding: 0,
		offset: reader.indent,
	};

	reader.skip();
	reader.advance(match[0].length, true);

	const column = reader.column;
	const offset = reader.offset;

	do {
		reader.advance(1, true);
	} while (reader.column - column < 5 && /[ \t]/.test(reader.line[reader.offset] ?? ""));

	const empty = reader.line[reader.offset] === undefined;
	const spaces = reader.column - column;

	if (spaces >= 5 || spaces < 1 || empty) {
		data.padding = match[0].length + 1;
		reader.column = column;
		reader.offset = offset;
		reader.partialTab = false;

		if (/[ \t]/.test(reader.line[reader.offset] ?? "")) {
			reader.advance(1, true);
		}
	} else {
		data.padding = match[0].length + spaces;
	}

	return data;
}

/** 同じリストに並ぶ項目か。 */
function sameList(a: ListData | null, b: ListData): boolean {
	return !!a && a.ordered === b.ordered && a.delimiter === b.delimiter && a.bullet === b.bullet;
}
