// 行内の要素と区切り記号を保持し、対応する記号を強調や打ち消し線にまとめる。
import type { MarkdownInline, State } from "ruvo/markdown-syntax";

/** 行内を読む間の、つなぎ替えられる要素。 */
export type Item = { node: MarkdownInline; prev: Item | null; next: Item | null };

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

export type Bracket = {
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

/** 行内の現在位置、要素の列と対応待ちの記号を保持する。 */
export class InlineState {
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

	/** 内側の要素をまとめ、使い切らなかった記号を次の組のために戻す。 */
	wrap(open: Delimiter, closer: Delimiter): Delimiter | null {
		const strike = closer.char === "~";
		const use = strike ? closer.count : closer.count >= 2 && open.count >= 2 ? 2 : 1;
		const node = {
			type: strike ? "delete" : use === 2 ? "strong" : "emphasis",
			children: [] as MarkdownInline[],
		} as const;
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
			return next;
		}

		return closer;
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

			closer = this.wrap(opener!, closer);
		}

		while (this.delimiters && this.delimiters !== bottom) {
			this.drop(this.delimiters);
		}
	}
}
