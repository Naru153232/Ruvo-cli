// SF Symbols の絵柄。iOS と macOS の配布版は OS の絵柄を出し、ほかは `fallback` を出す。
// この部品を使うアプリだけに、絵柄の Swift を組み込む。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { nativeAvailable, nativeView } from "ruvo/native";

export type SymbolViewProps = Omit<ElementProps["view"], "children" | "weight"> & {
	/** SF Symbols の名前。`house.fill` など。 */
	name: string;
	/** 縦横の大きさ。省略すると 24。 */
	size?: number;
	/** 絵柄の色。`#rrggbb` で指定する。省略すると CSS の文字の色 (タブの中では選択の色)。 */
	color?: string;
	/** 線の太さ。省略すると `regular`。 */
	weight?: "light" | "regular" | "medium" | "semibold" | "bold";
	/** 読み上げる名前。省略すると飾りとして扱う。 */
	label?: string;
	/** SF Symbols を使えない環境で表示するもの。 */
	fallback?: Child;
};

const SystemSymbol = nativeView("symbol", []);

/** SF Symbols を使えるか。iOS と macOS だけで true になる。 */
export function isSymbolAvailable(): boolean {
	return nativeAvailable("symbol");
}

/** SF Symbols の絵柄を 1 つ表示する。 */
export const SymbolView: Component<SymbolViewProps> = (props) => {
	const {
		name, size = 24, color, weight, label, fallback, style, class: given, className, ...rest
	} = props;
	const box = { width: size, height: size };

	return jsx("view", {
		...rest,
		class: ["ruvo-symbol", className ?? given].filter(Boolean).join(" "),
		role: label ? "img" : undefined,
		"aria-label": label,
		"aria-hidden": label ? undefined : true,
		style: typeof style === "string"
			? `width: ${size}px; height: ${size}px; ${style}`
			: { ...box, ...style },
		children: isSymbolAvailable()
			? jsx(SystemSymbol, { style: box, name, size, color: color ?? null, weight: weight ?? null })
			: fallback,
	});
};

// iOS の `Toolbar` が、OS の帯の絵柄にできる部品と見分ける。
Object.assign(SymbolView, { $$bar: "symbol" });
