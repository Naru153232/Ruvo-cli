// ruvo/compat-svg。`react-native-svg` の部品を、Ruvo の `svg` の要素にする。
import { jsx } from "ruvo/jsx-runtime";
import type { VNode } from "ruvo/jsx-runtime";
import { toStyle } from "ruvo/rn-style";

type Props = Record<string, any>;

/** 指定の要素を作る部品。 */
function element(tag: string): (props: Props) => VNode {
	return (props) => {
		const { ref: _ref, style, ...rest } = props;

		return jsx(tag, style === undefined ? rest : { ...rest, style: toStyle(style) });
	};
}

export const Svg = element("svg");
export const G = element("g");
export const Path = element("path");
export const Circle = element("circle");
export const Rect = element("rect");
export const Line = element("line");
export const Polyline = element("polyline");
export const Polygon = element("polygon");
export const Ellipse = element("ellipse");
export const Defs = element("defs");
export const ClipPath = element("clipPath");
export const LinearGradient = element("linearGradient");
export const RadialGradient = element("radialGradient");
export const Stop = element("stop");
export const Use = element("use");
export const Mask = element("mask");
const SvgSymbol = element("symbol");

export { SvgSymbol as Symbol };
export default Svg;
