// ruvo/rn-controls。React Native の Switch、ActivityIndicator、StatusBar。
import { getViewport } from "ruvo/app";
import { Spinner, Switch as RuvoSwitch } from "ruvo/controls";
import { jsx } from "ruvo/jsx-runtime";
import type { VNode } from "ruvo/jsx-runtime";
import { toStyle } from "ruvo/rn-style";
import { Screen } from "ruvo/screen";
import type { ScreenOptions } from "ruvo/screen";
import { useEffect } from "ruvo/state";

type Props = Record<string, any>;

export function Switch(props: Props & { onValueChange?: (value: boolean) => void }): VNode {
	return jsx(RuvoSwitch, { ...props, value: !!props.value, style: toStyle(props.style) } as any);
}

export function ActivityIndicator(props: Props): VNode {
	return jsx(Spinner, { ...props, style: toStyle(props.style) } as any);
}

/** 指定した項目だけを、画面の設定にする。 */
function screen(barStyle: string | undefined, hidden: boolean | undefined): ScreenOptions {
	const options: ScreenOptions = {};

	if (barStyle !== undefined) {
		options.statusBarContent =
			barStyle === "light-content" ? "light" : barStyle === "dark-content" ? "dark" : "auto";
	}

	if (hidden !== undefined) {
		options.statusBarHidden = hidden;
	}

	return options;
}

/** 表示している間、ステータスバーの設定を重ねる。背景色は変えられない。 */
function Bar(props: Props): null {
	const { barStyle, hidden } = props;

	useEffect(() => Screen.apply(screen(barStyle, hidden)), [barStyle, hidden]);

	return null;
}

/** 命令で指定した設定を外す関数。 */
const applied: { style?: () => void; hidden?: () => void } = {};

/** 表示する部品に、命令の関数を足したもの。 */
export const StatusBar = Object.assign(Bar, {
	setBarStyle(barStyle: string): void {
		applied.style?.();
		applied.style = Screen.apply(screen(barStyle, undefined));
	},
	setHidden(hidden: boolean): void {
		applied.hidden?.();
		applied.hidden = Screen.apply(screen(undefined, hidden));
	},
}) as typeof Bar & {
	setBarStyle(barStyle: string): void;
	setHidden(hidden: boolean): void;
	readonly currentHeight: number;
};

// 読むたびに今の値にするため、`Object.assign` ではなく定義で足す。
Object.defineProperty(StatusBar, "currentHeight", {
	get: () => getViewport().safeArea.top,
});
