// ruvo/compat-safe-area。`react-native-safe-area-context` の主な名前。
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type { VNode } from "ruvo/jsx-runtime";
import { SafeAreaView as RuvoSafeAreaView } from "ruvo/layout";
import { toStyle } from "ruvo/rn-style";

type Props = Record<string, any>;

/** 余白は Ruvo が画面の状態から直接読むので、中身を置く箱だけを作る。 */
export function SafeAreaProvider(props: Props): VNode {
	const { children, style } = props;

	return jsx("view", { style: toStyle([{ flex: 1 }, style]), children });
}

/** `edges` は辺の配列か、辺ごとの指定。`off` の辺は避けない。 */
export function SafeAreaView(props: Props): VNode {
	const { edges, style, ...rest } = props;
	const sides = !edges || Array.isArray(edges)
		? edges
		: Object.keys(edges).filter((edge) => edges[edge] !== "off");

	return jsx(RuvoSafeAreaView, { ...rest, edges: sides, style: toStyle(style) } as any);
}

/** 画面の端から避ける幅。 */
export function useSafeAreaInsets() {
	return useViewport().safeArea;
}

export function useSafeAreaFrame() {
	const { width, height } = useViewport();

	return { x: 0, y: 0, width, height };
}

/** 起動前の値はないので、ライブラリと同じく `null` にする。 */
export const initialWindowMetrics = null;
