// 押している間だけ、透明度や背景色を変える部品。React Native の TouchableOpacity と TouchableHighlight にあたる。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, Style } from "ruvo/jsx-runtime";
import { Pressable, type PressableProps } from "ruvo/pressable";

type TouchableBaseProps = Omit<PressableProps, "style"> & {
	/** いつものスタイル。 */
	style?: Style;
};

export type TouchableOpacityProps = TouchableBaseProps & {
	/** 押している間の透明度。省略すると 0.2。 */
	activeOpacity?: number;
};

export type TouchableHighlightProps = TouchableBaseProps & {
	/** 押している間の背景色。省略すると薄い灰色。 */
	underlayColor?: string;
	/** 押している間の透明度。省略すると 1。 */
	activeOpacity?: number;
};

/** いつものスタイルに、押している間の指定を重ねる。同じ指定は後の方が勝つ。 */
function overlay(style: Style | undefined, extra: Record<string, string | number>): Style {
	if (typeof style !== "string") {
		return { ...style, ...extra };
	}

	const text = Object.entries(extra)
		.map(([name, value]) => `${name.replace(/[A-Z]/g, (upper) => `-${upper.toLowerCase()}`)}:${value}`)
		.join(";");

	return `${style};${text}`;
}

/** 押している間だけ `pressedStyle` を重ねる箱を作る。 */
function touchable(
	kind: string,
	props: TouchableBaseProps,
	pressedStyle: Record<string, string | number>,
) {
	const { style, className, class: classAlias, ...rest } = props;

	return jsx(Pressable, {
		...rest,
		className: [kind, classAlias, className].filter(Boolean).join(" "),
		style: ({ pressed }: { pressed: boolean }) => (pressed ? overlay(style, pressedStyle) : style),
	});
}

/** 押している間、薄くなる箱。 */
export const TouchableOpacity: Component<TouchableOpacityProps> = (props) => {
	const { activeOpacity = 0.2, ...rest } = props;

	return touchable("ruvo-touchable-opacity", rest, { opacity: activeOpacity });
};

/** 押している間、背景色が変わる箱。 */
export const TouchableHighlight: Component<TouchableHighlightProps> = (props) => {
	const { underlayColor = "rgba(0, 0, 0, 0.12)", activeOpacity = 1, ...rest } = props;
	const pressedStyle: Record<string, string | number> = { backgroundColor: underlayColor };

	// 1 のときは書かず、利用者のスタイルの透明度を残す。
	if (activeOpacity !== 1) {
		pressedStyle.opacity = activeOpacity;
	}

	return touchable("ruvo-touchable-highlight", rest, pressedStyle);
};
