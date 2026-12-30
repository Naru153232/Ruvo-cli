// 出る・消える・繰り返しの動きを、子に付ける部品。
// 動きは default.css の keyframes を Engine が描くときに計算するので、毎フレームの JavaScript はない。
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";
import { useEffect, useLayoutEffect, useRef } from "ruvo/state";
import { useLingering } from "ruvo/timer";

/** 出る動きと消える動き。名前は現れる向きで、消えるときは同じ側へ戻る。 */
export type AnimationName =
	| "none"
	| "fade"
	| "fade_from_top"
	| "fade_from_bottom"
	| "fade_from_left"
	| "fade_from_right"
	| "slide_from_top"
	| "slide_from_bottom"
	| "slide_from_left"
	| "slide_from_right"
	| "zoom"
	| "pop"
	| "flip";

/** 表示している間の繰り返しの動き。 */
export type AnimationEffect = "pulse" | "blink" | "bounce" | "shake" | "swing" | "spin";

export type AnimatedProps = ElementProps["view"] & {
	/** false にすると、消える動きの後に取り除く。省略時は表示する。 */
	visible?: boolean;
	/** 出るときと消えるときの動き。省略すると `fade`、`effect` があれば `none`。 */
	animation?: AnimationName;
	/** 消えるときだけ別の動きにする。 */
	exit?: AnimationName;
	/** 繰り返しの動き。指定している間は、出る動きの代わりに動く。 */
	effect?: AnimationEffect;
	/** 1回の時間(ミリ秒)。 */
	duration?: number;
	/** 動き始めるまでの時間(ミリ秒)。消えるときは待たない。 */
	delay?: number;
	/** `effect` の回数。省略すると繰り返し続ける。 */
	repeat?: number;
	/** 表示をやめて、取り除いた後に呼ぶ。 */
	onDismiss?: () => void;
};

/** 消える動きの長さ(ミリ秒)。default.css の `ruvo-exit` と合わせる。 */
const CLOSING = 200;

/** `<Animated visible={open} animation="fade_from_bottom">` のように使う。 */
export const Animated: Component<AnimatedProps> = (props) => {
	const {
		visible = true,
		effect,
		animation = effect ? "none" : "fade",
		exit = animation,
		duration,
		delay,
		repeat,
		onDismiss,
		class: given,
		className,
		style,
		...rest
	} = props;

	// Engine が動きを省く場合は、退場の終了も待たない。
	const { reducedMotion } = useViewport();
	const shown = useLingering(visible, reducedMotion || exit === "none" ? 0 : duration ?? CLOSING);

	// 取り除くときは、最後に描いたときの関数を呼ぶ。
	const latest = useRef(onDismiss);

	useLayoutEffect(() => {
		latest.current = onDismiss;
	}, [onDismiss]);

	useEffect(() => {
		if (!shown) {
			return;
		}

		return () => latest.current?.();
	}, [shown]);

	if (!shown) {
		return null;
	}

	let motion = "";

	if (!visible) {
		motion = `ruvo-exit ruvo-exit-${exit}`;
	} else if (effect) {
		motion = `ruvo-effect-${effect}`;
	} else if (animation !== "none") {
		motion = `ruvo-enter ruvo-enter-${animation}`;
	}

	const timing = [
		duration === undefined ? "" : `animation-duration: ${duration}ms`,
		delay === undefined || !visible ? "" : `animation-delay: ${delay}ms`,
		repeat === undefined || !visible || !effect ? "" : `animation-iteration-count: ${repeat}`,
	].filter(Boolean).join("; ");

	return jsx("view", {
		...rest,
		class: [className ?? given, motion].filter(Boolean).join(" "),
		style: timing ? [styleText(style), timing].filter(Boolean).join("; ") : style,
		// 消える間は、操作も読み上げも受けない。
		pointerEvents: visible ? rest.pointerEvents : "none",
		"aria-hidden": visible ? rest["aria-hidden"] : true,
	});
};
