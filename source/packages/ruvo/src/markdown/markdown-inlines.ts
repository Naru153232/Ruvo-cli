// 段落や見出しの中身を一つずつ読み、行内の書式を組み立てる。
import { closeBracket, openBracket } from "ruvo/markdown-brackets";
import { InlineState } from "ruvo/markdown-inline-state";
import type { Item } from "ruvo/markdown-inline-state";
import { decodeEntity, ENTITY, ESCAPABLE, HTML_TAG } from "ruvo/markdown-syntax";
import type { MarkdownInline, State } from "ruvo/markdown-syntax";
import { linkify, merge } from "ruvo/markdown-text";

/** 段落や見出しの文字列を、行内の要素にする。 */
class InlineParser extends InlineState {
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
			openBracket(this, this.plain("["), false);
		} else if (char === "!" && this.text[this.pos + 1] === "[") {
			this.pos += 2;
			openBracket(this, this.plain("!["), true);
		} else if (char === "]") {
			closeBracket(this);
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
}

/** 文字列の行内の書式を読む。 */
export function inlines(text: string, state: State): MarkdownInline[] {
	const nodes = new InlineParser(state).parse(text.replace(/^[ \t\n]+|[ \t\n]+$/g, ""));

	return state.gfm ? linkify(nodes) : nodes;
}
