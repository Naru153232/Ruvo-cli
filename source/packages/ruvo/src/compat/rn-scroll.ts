// ruvo/rn-scroll。React Native の ScrollView と RefreshControl。
import { jsx } from "ruvo/jsx-runtime";
import type { ElementHandle, VNode } from "ruvo/jsx-runtime";
import { ScrollView as RuvoScrollView } from "ruvo/layout";
import { RefreshView } from "ruvo/refresh";
import { toStyle } from "ruvo/rn-style";

type Props = Record<string, any>;

export type ScrollViewProps = Props & {
	onScroll?: (event: any) => void;
	onLayout?: (event: any) => void;
};

/** `useRef<ScrollView>(null)` の型。 */
export type ScrollView = ElementHandle;

/** `ScrollView` の `refreshControl` に渡す指定。それ自身は何も表示しない。 */
export function RefreshControl(_props: Props): null {
	return null;
}

/** React Native の ScrollView は、残りの空間まで伸びる。 */
const GROW = { position: "relative", flexGrow: 1 };

export function ScrollView(props: ScrollViewProps): VNode {
	const { style, contentContainerStyle, refreshControl, ...rest } = props;
	const given = {
		...rest,
		style: toStyle([GROW, style]),
		contentContainerStyle: toStyle(contentContainerStyle),
	};

	// 引いて更新するのは、縦のスクロールだけ。
	if (refreshControl && !rest.horizontal) {
		return jsx(RefreshView, { ...given, ...refreshControl.props } as any);
	}

	return jsx(RuvoScrollView, given as any);
}
