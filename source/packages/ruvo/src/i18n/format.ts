// ruvo/format。言語ごとの複数形、数値、通貨、日付の書き方。
// Intl があれば任せる。ない環境(QuickJS を使う Android など)では、主な言語の規則を使う。
import { message } from "ruvo/messages";


export type PluralCategory = "zero" | "one" | "two" | "few" | "many" | "other";

type Rule = (n: number, isInteger: boolean, ten: number, hundred: number) => PluralCategory;

/** `n` が `from` から `to` の整数かを返す。 */
function within(n: number, from: number, to: number): boolean {
	return Number.isInteger(n) && n >= from && n <= to;
}

/** 東スラブ語の規則。 */
const eastSlavic: Rule = (_n, isInteger, ten, hundred) => {
	if (!isInteger) {
		return "other";
	}

	if (ten === 1 && hundred !== 11) {
		return "one";
	}

	return within(ten, 2, 4) && !within(hundred, 12, 14) ? "few" : "many";
};

/** 南スラブ語の規則。 */
const southSlavic: Rule = (_n, isInteger, ten, hundred) => {
	if (isInteger && ten === 1 && hundred !== 11) {
		return "one";
	}

	return isInteger && within(ten, 2, 4) && !within(hundred, 12, 14) ? "few" : "other";
};

/** CLDR の規則を、同じ数え方をする言語ごとにまとめる。ここにない言語は 1 だけが `one`。 */
const RULES: [string, Rule][] = [
	["id ja km ko lo ms my th vi yue zh", () => "other"],
	["fr hy pt", (n) => (n >= 0 && n < 2 ? "one" : "other")],
	["am bn fa gu hi kn mr zu", (n) => (n >= 0 && n <= 1 ? "one" : "other")],
	["be ru uk", eastSlavic],
	["bs hr sr", southSlavic],
	["pl", (n, isInteger, ten, hundred) => {
		if (!isInteger) {
			return "other";
		}

		if (n === 1) {
			return "one";
		}

		return within(ten, 2, 4) && !within(hundred, 12, 14) ? "few" : "many";
	}],
	["cs sk", (n, isInteger) => {
		if (!isInteger) {
			return "many";
		}

		return n === 1 ? "one" : within(n, 2, 4) ? "few" : "other";
	}],
	["lt", (_n, isInteger, ten, hundred) => {
		if (!isInteger) {
			return "many";
		}

		if (within(hundred, 11, 19) || ten === 0) {
			return "other";
		}

		return ten === 1 ? "one" : "few";
	}],
	["lv", (_n, _isInteger, ten, hundred) => {
		if (ten === 0 || within(hundred, 11, 19)) {
			return "zero";
		}

		return ten === 1 ? "one" : "other";
	}],
	["ro", (n, isInteger, _ten, hundred) => {
		if (n === 1) {
			return "one";
		}

		return !isInteger || n === 0 || within(hundred, 1, 19) ? "few" : "other";
	}],
	["sl", (_n, isInteger, _ten, hundred) => {
		if (isInteger && hundred === 1) {
			return "one";
		}

		if (isInteger && hundred === 2) {
			return "two";
		}

		return !isInteger || within(hundred, 3, 4) ? "few" : "other";
	}],
	["ar", (n, _isInteger, _ten, hundred) => {
		if (n === 0) {
			return "zero";
		}

		if (n === 1 || n === 2) {
			return n === 1 ? "one" : "two";
		}

		return within(hundred, 3, 10) ? "few" : within(hundred, 11, 99) ? "many" : "other";
	}],
	["he iw", (n) => (n === 1 ? "one" : n === 2 ? "two" : "other")],
	["ga", (n) => (n === 1 ? "one" : n === 2 ? "two" : within(n, 3, 6) ? "few" : within(n, 7, 10) ? "many" : "other")],
	["cy", (n) => (["zero", "one", "two", "few"] as const)[n] ?? (n === 6 ? "many" : "other")],
];

/** 数に合う複数形の種類を返す。 */
export function pluralCategory(locale: string, count: number): PluralCategory {
	if (!Number.isFinite(count)) {
		return "other";
	}

	if (typeof Intl !== "undefined" && Intl.PluralRules) {
		return new Intl.PluralRules(locale).select(count) as PluralCategory;
	}

	const language = locale.split(/[-_]/)[0]!.toLowerCase();
	const rule = RULES.find(([languages]) => languages.split(" ").includes(language))?.[1];
	const n = Math.abs(count);

	return rule ? rule(n, Number.isInteger(n), n % 10, n % 100) : n === 1 ? "one" : "other";
}

/** 小数点に `,` を使い、桁を `.` で区切る言語と、空白で区切る言語。 */
const DOT_GROUP = "ca da de el es id it nl pt ro sl tr vi".split(" ");
const SPACE_GROUP = "be bg cs et fi fr hu lt lv nb nn no pl ru sk sv uk".split(" ");

/** Intl がないときの数値の書き方。 */
function plainNumber(
	language: string,
	value: number,
	minimum: number,
	maximum: number,
	grouping = true,
): string {
	if (!Number.isFinite(value)) {
		return String(value);
	}

	const absolute = Math.abs(value);
	// `toFixed` は 1e21 以上を指数で書くので、整数として全部の桁を出す。
	const fixed = absolute < 1e21
		? absolute.toFixed(maximum)
		: `${BigInt(absolute)}${maximum > 0 ? "." + "0".repeat(maximum) : ""}`;
	const [whole = "", decimals = ""] = fixed.split(".");
	let fraction = decimals;

	while (fraction.length > minimum && fraction.endsWith("0")) {
		fraction = fraction.slice(0, -1);
	}

	const group = DOT_GROUP.includes(language) ? "." : SPACE_GROUP.includes(language) ? "\u00a0" : ",";
	const point = group === "," ? "." : ",";
	// 丸めて 0 になった負の数に、符号を付けない。
	const sign = value < 0 && /[1-9]/.test(fixed) ? "-" : "";
	const digits = grouping ? whole.replace(/\B(?=(\d{3})+$)/g, group) : whole;

	return sign + digits + (fraction ? point + fraction : "");
}

/** 数値を言語の書き方にする。 */
export function formatNumber(locale: string, value: number, options?: Intl.NumberFormatOptions): string {
	if (typeof Intl !== "undefined" && Intl.NumberFormat) {
		return new Intl.NumberFormat(locale, options).format(value);
	}

	if (options?.style === "currency") {
		if (!options.currency) {
			throw new TypeError(message("format.currency"));
		}

		return plainCurrency(locale, value, options.currency, options);
	}

	const minimum = options?.minimumFractionDigits ?? 0;
	const percent = options?.style === "percent";
	const maximum = options?.maximumFractionDigits ?? Math.max(minimum, percent ? 0 : 3);
	const language = locale.split(/[-_]/)[0]!.toLowerCase();
	const grouping = options?.useGrouping !== false;
	const text = plainNumber(language, percent ? value * 100 : value, minimum, maximum, grouping);

	if (!percent) {
		return text;
	}

	if (language === "tr") {
		return `%${text}`;
	}

	const spaced = SPACE_GROUP.includes(language) || ["ca", "da", "de", "es"].includes(language);

	return spaced ? `${text}\u00a0%` : `${text}%`;
}

const SYMBOLS: Record<string, string> = {
	CNY: "CN¥",
	EUR: "€",
	GBP: "£",
	INR: "₹",
	JPY: "¥",
	KRW: "₩",
	USD: "$",
};

/** Intl がないときの金額の書き方。 */
function plainCurrency(
	locale: string,
	value: number,
	currency: string,
	options?: Intl.NumberFormatOptions,
): string {
	const language = locale.split(/[-_]/)[0]!.toLowerCase();
	const code = currency.toUpperCase();
	const digits = ["JPY", "KRW", "VND"].includes(code) ? 0 : 2;
	// 片方だけを指定したときは、もう片方をそれに合わせる。
	const maximum = options?.maximumFractionDigits
		?? Math.max(digits, options?.minimumFractionDigits ?? 0);
	const minimum = options?.minimumFractionDigits ?? Math.min(digits, maximum);
	const grouping = options?.useGrouping !== false;
	const amount = plainNumber(language, value, minimum, maximum, grouping);
	const symbol = SYMBOLS[code] ?? code;

	if (DOT_GROUP.includes(language) || SPACE_GROUP.includes(language)) {
		return `${amount}\u00a0${symbol}`;
	}

	return amount.startsWith("-") ? `-${symbol}${amount.slice(1)}` : symbol + amount;
}

/** 金額を言語の書き方にする。 */
export function formatCurrency(locale: string, value: number, currency: string): string {
	if (typeof Intl !== "undefined" && Intl.NumberFormat) {
		return new Intl.NumberFormat(locale, { style: "currency", currency }).format(value);
	}

	return plainCurrency(locale, value, currency);
}

/** 日付を言語の書き方にする。 */
export function formatDate(locale: string, date: Date | number, options?: Intl.DateTimeFormatOptions): string {
	if (typeof Intl !== "undefined" && Intl.DateTimeFormat) {
		return new Intl.DateTimeFormat(locale, options).format(date);
	}

	const value = new Date(date);
	const [language = "", region] = locale.toLowerCase().split(/[-_]/);
	const year = String(value.getFullYear());
	const month = String(value.getMonth() + 1).padStart(2, "0");
	const day = String(value.getDate()).padStart(2, "0");

	if (["hu", "ja", "ko", "lt", "sv", "zh"].includes(language)) {
		return [year, month, day].join(language === "lt" || language === "sv" ? "-" : "/");
	}

	if (language === "en" && (region === undefined || region === "us")) {
		return [month, day, year].join("/");
	}

	const dotted = ["bg", "cs", "de", "et", "fi", "lv", "nb", "no", "pl", "ro", "ru", "sk", "sl", "tr", "uk"];

	return [day, month, year].join(dotted.includes(language) ? "." : "/");
}
