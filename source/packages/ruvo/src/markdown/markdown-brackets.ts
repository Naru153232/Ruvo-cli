// 角かっこの対応を取り、参照や定義を使ってリンク、画像、脚注を組み立てる。
import type { Bracket, InlineState, Item } from "ruvo/markdown-inline-state";
import { destination, LABEL, normalize, spnl, TITLE, unescape } from "ruvo/markdown-syntax";
import type { MarkdownInline, Reference } from "ruvo/markdown-syntax";
import { merge, plainText } from "ruvo/markdown-text";

/** `[` か `![` を覚える。 */
export function openBracket(reader: InlineState, item: Item, image: boolean): void {
	if (reader.brackets) {
		reader.brackets.after = true;
	}

	reader.brackets = {
		item, prev: reader.brackets, delimiter: reader.delimiters, index: reader.pos,
		image, active: true, after: false,
	};
}

/** 直後の URL を優先し、なければ文書の参照定義を調べる。 */
function linkTarget(reader: InlineState, opener: Bracket, start: number): Reference | null {
	let target: Reference | null = null;

	if (reader.text[reader.pos] === "(") {
		const found = destination(reader.text, spnl(reader.text, reader.pos + 1));

		if (found) {
			const [href, end] = found;
			let at = spnl(reader.text, end);
			const quoted = at > end ? TITLE.exec(reader.text.slice(at)) : null;
			let title = "";

			if (quoted) {
				title = unescape(quoted[0].slice(1, -1));
				at = spnl(reader.text, at + quoted[0].length);
			}

			if (reader.text[at] === ")") {
				reader.pos = at + 1;
				target = { href, title };
			}
		}
	}

	if (!target) {
		const label = LABEL.exec(reader.text.slice(start));
		let name = "";

		if (label && label[0].length > 2) {
			name = label[0].slice(1, -1);
		} else if (!opener.after) {
			name = reader.text.slice(opener.index, start - 1);
		}

		const found = name ? reader.state.refs.get(normalize(name)) : undefined;

		if (found) {
			target = found;
			reader.pos = start + (label ? label[0].length : 0);
		}
	}

	return target;
}

/** `]` を読み、リンク、画像、脚注にする。 */
export function closeBracket(reader: InlineState): void {
	const start = ++reader.pos;
	const opener = reader.brackets;

	if (!opener) {
		reader.plain("]");

		return;
	}

	if (!opener.active) {
		reader.plain("]");
		reader.brackets = opener.prev;

		return;
	}

	const target = linkTarget(reader, opener, start);

	if (!target) {
		reader.brackets = opener.prev;
		reader.pos = start;

		if (!footnote(reader, opener)) {
			reader.plain("]");
		}

		return;
	}

	appendLink(reader, opener, target);
}

/** 強調を閉じて、リンクか画像の子を一つの要素にまとめる。 */
function appendLink(reader: InlineState, opener: Bracket, target: Reference): void {
	reader.emphasis(opener.delimiter);

	const children: MarkdownInline[] = [];

	for (let item = opener.item.next; item; item = item.next) {
		children.push(item.node);
	}

	reader.tail = opener.item.prev!;
	reader.tail.next = null;

	if (opener.image) {
		reader.push({ type: "image", src: target.href, title: target.title, alt: plainText(children) });
	} else {
		reader.push({ type: "link", href: target.href, title: target.title, children: merge(children) });
	}

	reader.brackets = opener.prev;

	// リンクの中にリンクは作れない。
	if (!opener.image) {
		for (let bracket = reader.brackets; bracket; bracket = bracket.prev) {
			if (!bracket.image) {
				bracket.active = false;
			}
		}
	}
}

/** `[^名前]` が定義のある脚注なら、番号を付ける。 */
function footnote(reader: InlineState, opener: Bracket): boolean {
	const inside = reader.text.slice(opener.index, reader.pos - 1);

	if (!reader.state.gfm || inside[0] !== "^" || inside.length < 2) {
		return false;
	}

	const label = normalize(inside.slice(1));

	if (!reader.state.footnotes.has(label)) {
		return false;
	}

	let note = reader.state.used.find((entry) => entry.label === label);

	if (!note) {
		note = { label, number: reader.state.used.length + 1, children: [] };
		reader.state.used.push(note);
	}

	// `![^1]` の `!` は文字として残す。
	while (reader.delimiters && reader.delimiters !== opener.delimiter) {
		reader.drop(reader.delimiters);
	}

	reader.tail = opener.item.prev!;
	reader.tail.next = null;

	if (opener.image) {
		reader.plain("!");
	}

	reader.push({ type: "footnote", label, number: note.number });

	return true;
}
