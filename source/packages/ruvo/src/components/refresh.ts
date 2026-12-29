// ruvo/refresh。上端より下へ引いて離すと更新する、縦スクロールの部品。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { Spinner } from "ruvo/controls";
import { builtinLabel } from "ruvo/locale";
import { ScrollView } from "ruvo/layout";
import type { ScrollProps } from "ruvo/layout";

export type RefreshViewProps = ElementProps["view"] & ScrollProps & {
	/** 更新中。上に進行中の表示を出し、次の依頼は受け付けない。 */
	refreshing: boolean;
	onRefresh: () => void;
	/** `false` にすると、引いても更新しない。 */
	enabled?: boolean;
	/** 進行中の表示の色。 */
	tintColor?: string;
	/** `tintColor` の別名。最初の色を使う。 */
	colors?: readonly string[];
	size?: "small" | "default" | "large";
	/** 進行中の表示の下に出す文字と、その色。 */
	title?: string;
	titleColor?: string;
	/** 進行中の表示の背景色。 */
	progressBackgroundColor?: string;
	/** 進行中の表示を下げる長さ(px)。 */
	progressViewOffset?: number;
} & Parts<"indicator" | "content">;

/** 更新中の表示を作る。指定がなければ、進行中の印だけにする。 */
function indicator(props: RefreshViewProps): Child {
	const { tintColor, colors, size, title, titleColor, progressViewOffset } = props;
	const background = props.progressBackgroundColor;
	const spinner = jsx(Spinner, {
		"aria-label": title ?? builtinLabel("refreshing"),
		color: tintColor ?? colors?.[0],
		size: size === "large" ? "large" : undefined,
	});

	if (title === undefined && background === undefined && progressViewOffset === undefined) {
		return spinner;
	}

	const style: Record<string, string> = { "align-items": "center" };

	if (background !== undefined) {
		style["background-color"] = background;
	}

	if (progressViewOffset !== undefined) {
		style["padding-top"] = `${progressViewOffset}px`;
	}

	return jsx("view", {
		class: "ruvo-refresh-indicator",
		style,
		children: [
			spinner,
			title === undefined
				? null
				: jsx("text", {
					style: titleColor === undefined ? undefined : { color: titleColor },
					children: title,
				}),
		],
	});
}

/** `ScrollView` に、引いて更新する操作を足す。 */
export const RefreshView: Component<RefreshViewProps> = (props) => {
	const {
		refreshing,
		onRefresh,
		enabled = true,
		tintColor,
		colors,
		size,
		title,
		titleColor,
		progressBackgroundColor,
		progressViewOffset,
		children,
		class: given,
		className,
		...rest
	} = props;
	// `ScrollView` として作り、中の部品が自動でスクロールできる入れ物にする。
	return jsx(ScrollView, {
		// 中身が収まっていても、引いて更新できるようにする。
		alwaysBounceVertical: true,
		...rest,
		class: className ?? given,
		onRefresh: () => {
			if (enabled && !refreshing) {
				onRefresh();
			}
		},
		children: jsx("view", {
			class: "ruvo-refresh-content",
			children: [
				refreshing ? indicator(props) : null,
				children,
			],
		}),
	});
};

withParts(RefreshView, {
	indicator: "ruvo-refresh-indicator",
	content: "ruvo-refresh-content",
});
