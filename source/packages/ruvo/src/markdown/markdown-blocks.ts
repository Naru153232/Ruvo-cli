// 開いたブロックの継続と終了を行ごとに判定し、ブロックの木を組み立てる。
import { startBlock } from "ruvo/markdown-block-start";
import { BlockState, cells } from "ruvo/markdown-block-state";
import { HTML_CLOSE } from "ruvo/markdown-syntax";
import type { Node } from "ruvo/markdown-syntax";

/** 行を 1 つずつ読んで、ブロックの木を作る。 */
export class BlockParser extends BlockState {
	/** コードの字下げを取り除き、囲みを閉じる記号があればそこで確定する。 */
	continueCode(node: Node): 0 | 1 | 2 {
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
				return this.continueCode(node);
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

			const result = startBlock(this, container);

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

		this.append(container);
	}

	/** 継続中のブロックへこの行を足すか、新しい段落を開く。 */
	append(container: Node): void {
		const kind = container.kind;

		if (kind === "code" || kind === "html") {
			this.addLine();

			if (kind === "html" && container.htmlType <= 5 &&
				HTML_CLOSE[container.htmlType - 1]!.test(this.line.slice(this.offset))) {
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
