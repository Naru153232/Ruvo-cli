// iOS の OS 標準のタブバー (SwiftUI の TabView) を使うタブ。iOS 26 以降は Liquid Glass になる。
// 使えない環境では、Ruvo が描くガラス風の BottomTabs にする。
// `BottomTabs` も OS のタブバーを使う。ここは中身の上に重ねる表示にする名前。
import { useBottomTabView } from "ruvo/bottom-tab";
import type { BottomTabViewProps } from "ruvo/bottom-tab";
import { BottomTabs } from "ruvo/bottom-tabs";
import type { BottomTabsProps } from "ruvo/bottom-tabs";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component } from "ruvo/jsx-runtime";
import { nativeAvailable } from "ruvo/native";
import type { TabAnimationProps, TabItemProps } from "ruvo/tab-items";

export type NativeBottomTabsProps = Omit<BottomTabsProps, "appearance" | "renderTab" | "renderBar" | "labels">;

/** OS 標準のタブバーが使えるか。iOS だけで true になる。 */
export function isNativeTabBarAvailable(): boolean {
	return nativeAvailable("tabBar");
}

/** 非推奨の警告を出したか。`NativeBottomTab.View` もここを通るので、一度だけ知らせる。 */
let warned = false;

/**
 * OS 標準のタブバーを、子の上に重ねて下に置く。使えない環境では、ガラス風の BottomTabs にする。
 *
 * @deprecated 次の版で削除します。`BottomTabs` に `appearance="glass"` を指定してください。
 */
export const NativeBottomTabs: Component<NativeBottomTabsProps> = (props) => {
	if (!warned) {
		warned = true;
		console.warn(
			"NativeBottomTab と NativeBottomTabs は非推奨で、次の版で削除します。"
				+ "BottomTab か BottomTabs に appearance=\"glass\" を指定してください。",
		);
	}

	const { children, ...given } = props;

	return jsx(BottomTabs, { ...given, appearance: "glass", children: children as Child });
};

export type NativeBottomTabViewProps = Omit<NativeBottomTabsProps, "items" | "value" | "onChange">
	& Pick<BottomTabViewProps, "value" | "defaultValue" | "onChange">
	& TabAnimationProps
	& { options?: Pick<NativeBottomTabsProps, "tint" | "inactiveTint" | "hidden"> & TabAnimationProps };

/** タブ 1 つ。`NativeBottomTab.View` の直下に置く。 */
const Item: Component<TabItemProps> = () => null;

const View: Component<NativeBottomTabViewProps> = (props) => {
	const {
		options, value, defaultValue, onChange, children, animation, animationDuration, ...given
	} = props;
	const {
		animation: name = animation, animationDuration: time = animationDuration, ...bar
	} = options ?? {};
	const tabs = useBottomTabView(Item, {
		value, defaultValue, onChange, children, animation: name, animationDuration: time,
	});

	return jsx(NativeBottomTabs, { ...given, ...bar, ...tabs });
};

/**
 * `BottomTab` と同じ書き方で、OS 標準のタブバーを使う。
 *
 * @deprecated 次の版で削除します。`BottomTab.View` の `options` に `appearance: "glass"` を指定してください。
 */
export const NativeBottomTab = { View, Item };
