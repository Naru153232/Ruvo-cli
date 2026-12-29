// ruvo/i18n。文言を言語ごとに持ち、表示する言語を切り替える。Intl がない環境でも動く。
import { formatCurrency, formatDate, formatNumber, pluralCategory } from "ruvo/format";
import type { PluralCategory } from "ruvo/format";
import { localeDirection, systemLocale } from "ruvo/locale";
import { state } from "ruvo/state";

export { systemLocale };

/** `count` で使い分ける文言。言語の規則にない形は `other` にする。`zero` は `count` が 0 なら使う。 */
export type Plural = Partial<Record<PluralCategory, string>> & { other: string };

export type Messages = Record<string, string | Plural>;

export type I18nOptions<T extends Messages> = {
	/** 言語のタグ(`ja`、`en-US` など)ごとの文言。 */
	messages: Record<string, T>;
	/** 文言がない言語や項目で使う言語。 */
	fallback: string;
	/** 最初の言語。省略すると端末の言語を使う。 */
	locale?: string;
};

export type I18n<T extends Messages> = {
	/** 使っている言語。読んだコンポーネントは、切り替えで描き直す。 */
	readonly locale: string;
	/** 文言を持つ言語の一覧。 */
	readonly locales: readonly string[];
	/** 使っている言語を書く向き。画面の根の `style={{ direction }}` に渡す。 */
	readonly direction: "ltr" | "rtl";
	setLocale(locale: string): void;
	/** `{name}` を `params` の値に置き換えた文言を返す。なければキーを返す。 */
	t(key: keyof T & string, params?: Record<string, string | number>): string;
	/** 使っている言語の書き方で数値を書く。 */
	formatNumber(value: number, options?: Intl.NumberFormatOptions): string;
	/** 通貨は `JPY`、`USD` などのコードで指定する。 */
	formatCurrency(value: number, currency: string): string;
	/** `options` は Intl がない環境では使わず、年月日を数字で書く。 */
	formatDate(date: Date | number, options?: Intl.DateTimeFormatOptions): string;
};

/** 中国語は地域から書体を決め、簡体字と繁体字を取り違えないようにする。 */
function chineseScript(tag: string): string {
	return /-(hant|tw|hk|mo)\b/.test(tag) ? "hant" : "hans";
}

/** `ja-JP`、`ja` の順に照合し、なければ同じ言語の別の地域の文言を選ぶ。 */
function pick(locales: readonly string[], wanted: string | undefined, fallback: string): string {
	const full = wanted?.replace(/_/g, "-").toLowerCase() ?? "";
	let tag = full;

	while (tag) {
		const found = locales.find((locale) => locale.toLowerCase() === tag);

		if (found !== undefined) {
			return found;
		}

		tag = tag.slice(0, Math.max(tag.lastIndexOf("-"), 0));
	}

	const language = full.split("-")[0];
	const related = locales.find((locale) => {
		const other = locale.toLowerCase();

		if (!language || other.split("-")[0] !== language) {
			return false;
		}

		return language !== "zh" || chineseScript(other) === chineseScript(full);
	});

	return related ?? fallback;
}

/** 文言の切り替えを作る。ファイルの直下で一度だけ呼ぶ。 */
export function createI18n<T extends Messages>(options: I18nOptions<T>): I18n<T> {
	const { messages, fallback } = options;
	const locales = Object.keys(messages);
	const current = state(pick(locales, options.locale ?? systemLocale(), fallback));

	/** 指定の言語、なければ代わりの言語から文言を探す。 */
	function find(key: string): string | Plural | undefined {
		for (const locale of [current.value, fallback]) {
			const table = messages[locale];

			if (table && Object.hasOwn(table, key)) {
				return table[key];
			}
		}

		return undefined;
	}

	/** 書式に使う言語。文言と端末の言語が同じなら、地域まで分かる端末の方を使う。 */
	function formatLocale(): string {
		const device = systemLocale();
		const language = current.value.split("-")[0]!.toLowerCase();

		return device && device.split("-")[0]!.toLowerCase() === language && !current.value.includes("-")
			? device
			: current.value;
	}

	return {
		get direction() {
			return localeDirection(current.value);
		},
		formatNumber: (value, options) => formatNumber(formatLocale(), value, options),
		formatCurrency: (value, currency) => formatCurrency(formatLocale(), value, currency),
		formatDate: (date, options) => formatDate(formatLocale(), date, options),
		get locale() {
			return current.value;
		},
		locales,
		setLocale(locale) {
			current.value = pick(locales, locale, fallback);
		},
		t(key, params) {
			const found = find(key);

			if (found === undefined) {
				return key;
			}

			let text: string;

			if (typeof found === "string") {
				text = found;
			} else {
				const count = Number(params?.count);
				// 文言がない言語の代わりの文は、代わりの言語の規則で数える。
				const owner = Object.hasOwn(messages[current.value] ?? {}, key) ? current.value : fallback;
				const category = count === 0 && found.zero !== undefined ? "zero" : pluralCategory(owner, count);

				text = found[category] ?? found.other;
			}

			return text.replace(/\{(\w+)\}/g, (whole, name: string) =>
				params && Object.hasOwn(params, name) ? String(params[name]) : whole,
			);
		},
	};
}
