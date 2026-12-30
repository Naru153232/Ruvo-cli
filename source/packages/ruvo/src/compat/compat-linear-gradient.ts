// ruvo/compat-linear-gradient。`expo-linear-gradient` と `react-native-linear-gradient` を、
// CSS の `linear-gradient` で描く。
import { jsx } from "ruvo/jsx-runtime";
import type { VNode } from "ruvo/jsx-runtime";
import { toStyle } from "ruvo/rn-style";

type Point = { x: number; y: number } | [number, number];

type Props = Record<string, any>;

/** 点は、オブジェクトか配列で書ける。 */
function point(value: Point): [number, number] {
	return Array.isArray(value) ? value : [value.x, value.y];
}

/** 色と位置の並びから CSS の値を作る。 */
function gradient(props: Props): string {
	const { colors, locations, useAngle, angle = 0 } = props;
	const [x1, y1] = point(props.start ?? { x: 0.5, y: 0 });
	const [x2, y2] = point(props.end ?? { x: 0.5, y: 1 });
	const dx = x2 - x1;
	const dy = y2 - y1;
	let direction: string;
	// 0 と 1 の位置を、CSS の勾配の線の上の割合にする。
	let from = 0;
	let to = 1;

	if (useAngle) {
		direction = `${angle}deg`;
	} else if (dx === 0 && dy !== 0) {
		direction = dy > 0 ? "to bottom" : "to top";
		from = dy > 0 ? y1 : 1 - y1;
		to = dy > 0 ? y2 : 1 - y2;
	} else if (dy === 0 && dx !== 0) {
		direction = dx > 0 ? "to right" : "to left";
		from = dx > 0 ? x1 : 1 - x1;
		to = dx > 0 ? x2 : 1 - x2;
	} else if (Math.abs(dx) === 1 && Math.abs(dy) === 1) {
		direction = `to ${dy > 0 ? "bottom" : "top"} ${dx > 0 ? "right" : "left"}`;
	} else {
		// ほかの斜めの向きは、正方形でない箱では近似になる。
		direction = `${(Math.atan2(dx, -dy) * 180) / Math.PI}deg`;
	}

	const stops = (colors as string[]).map((color, i) => {
		const at = locations?.[i] ?? (colors.length > 1 ? i / (colors.length - 1) : 0);

		return `${color} ${(from + (to - from) * at) * 100}%`;
	});

	return `linear-gradient(${direction}, ${stops.join(", ")})`;
}

export function LinearGradient(props: Props): VNode {
	const { colors, locations, start, end, useAngle, angle, angleCenter, dither, style, ...rest } = props;

	return jsx("view", {
		...rest,
		style: toStyle([{ position: "relative" }, style, { backgroundImage: gradient(props) }]),
	});
}

export default LinearGradient;
