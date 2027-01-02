// 起動画面。読み込みが終わるまで画面全体を覆う。中身を書かなければ、アプリのアイコンを中央に置く。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
// 出る・消える動きの名前は `Animated` と同じで、同じ keyframes を使う。
import type { AnimationName } from "ruvo/animated";
import { useViewport } from "ruvo/app";
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { appIcon, appName, splashColor } from "ruvo/app-info";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";
import { useDismiss, useExit, useExitContent } from "ruvo/timer";

export type SplashViewProps = ElementProps["view"] & {
	/** false にすると消える。省略時は表示する。 */
	visible?: boolean;
	/** 出るときと消えるときの動き。省略すると、出るときは動かず、消えるときは `fade`。 */
	animation?: AnimationName;
	/** 消えるときだけ別の動きにする。 */
	exit?: AnimationName;
	/** 1回の時間(ミリ秒)。 */
	duration?: number;
	/** 表示をやめて、取り除いた後に呼ぶ。 */
	onDismiss?: () => void;
} & Parts<"icon" | "name">;

/** 消える動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = 250;

/** アイコンの指定がなければ、アプリ名を表示する。 */
function fallback(): VNode {
	return appIcon
		? jsx("image", { src: appIcon, alt: appName, class: "ruvo-splash-icon" })
		: jsx("text", { class: "ruvo-splash-name", children: appName });
}

/** `if (!ready) return <SplashView />;` か、`<SplashView visible={!ready} />` のように使う。 */
export const SplashView: Component<SplashViewProps> = (props) => {
	const {
		visible = true,
		animation,
		exit = animation,
		duration,
		onDismiss,
		children,
		class: given,
		className,
		style,
		...rest
	} = props;

	// Engine が動きを省く場合は、退場の終了も待たない。
	const { reducedMotion } = useViewport();
	const [shown, leaving] = useExit(
		visible, reducedMotion || exit === "none" ? 0 : duration ?? CLOSING,
	);

	const content = useExitContent(visible, shown, children);

	useDismiss(shown, onDismiss);

	if (!shown) {
		return null;
	}

	const custom = className ?? given;
	// 利用者が見た目を指定したら、設定の背景色で上書きしない。
	const background = splashColor && !custom && !style ? { backgroundColor: splashColor } : style;

	let motion = "";

	if (!visible) {
		// 指定がなければ、起動画面の既定のフェードで消える。
		motion = exit === undefined ? "ruvo-leaving" : `ruvo-exit ruvo-exit-${exit}`;
	} else if (animation !== undefined && animation !== "none") {
		motion = `ruvo-enter ruvo-enter-${animation}`;
	}

	const timed = duration === undefined
		? background
		: [styleText(background), `animation-duration: ${duration}ms`].filter(Boolean).join("; ");

	return jsx("view", {
		...rest,
		...leaving,
		class: ["ruvo-splash", custom, motion].filter(Boolean).join(" "),
		pointerEvents: visible ? undefined : "none",
		style: timed,
		children: content ?? fallback(),
	});
};

withParts(SplashView, { icon: "ruvo-splash-icon", name: "ruvo-splash-name" });
