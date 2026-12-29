// 図形、文字、画像を座標で置く Canvas。描く処理は Engine にあり、ここでは命令を送るだけにする。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps } from "ruvo/jsx-runtime";

type Common = {
	/** 0 から 1。省略すると 1。 */
	opacity?: number;
};

/** グラデーションの色。`offset` は 0 から 1 で、昇順に並べる。 */
export type CanvasStop = {
	offset: number;
	color: string;
};

/** 2 点の間で色を変えるグラデーション。座標は Canvas の中の位置。 */
export type CanvasLinearGradient = {
	type: "linear";
	x1: number;
	y1: number;
	x2: number;
	y2: number;
	stops: readonly CanvasStop[];
};

/** 中心から外側へ色を変えるグラデーション。`x` と `y` は Canvas の中の中心。 */
export type CanvasRadialGradient = {
	type: "radial";
	x: number;
	y: number;
	radius: number;
	stops: readonly CanvasStop[];
};

/** CSS の書き方の色か、グラデーション。 */
export type CanvasPaint = string | CanvasLinearGradient | CanvasRadialGradient;

type Stroke = {
	/** 線の色。 */
	stroke?: CanvasPaint;
	/** 線の太さ。省略すると 1。線は辺の中央に引く。 */
	lineWidth?: number;
	/** 線と隙間の長さの繰り返し。省略すると実線。 */
	dash?: readonly number[];
	/** 線の端の形。省略すると `"butt"`。 */
	cap?: "butt" | "round" | "square";
	/** 線の角の形。省略すると `"miter"`。 */
	join?: "miter" | "round" | "bevel";
};

type Outline = Stroke & {
	/** `stroke` もなければ、要素の文字の色で塗る。 */
	fill?: CanvasPaint;
};

type FillRule = {
	/** 形が重なる部分の塗り方。省略すると `"nonzero"`。 */
	fillRule?: "nonzero" | "evenodd";
};

/** 四角形。`radius` で角を丸める。 */
export type CanvasRect = Common & Outline & {
	type: "rect";
	x: number;
	y: number;
	width: number;
	height: number;
	radius?: number;
};

/** 円。`x` と `y` は中心。 */
export type CanvasCircle = Common & Outline & {
	type: "circle";
	x: number;
	y: number;
	radius: number;
};

/** 楕円。`x` と `y` は中心。 */
export type CanvasEllipse = Common & Outline & {
	type: "ellipse";
	x: number;
	y: number;
	radiusX: number;
	radiusY: number;
};

/** 2 点を結ぶ線。`stroke` を省略すると、要素の文字の色で引く。 */
export type CanvasLine = Common & Stroke & {
	type: "line";
	x1: number;
	y1: number;
	x2: number;
	y2: number;
};

/** 多角形。点を順に結ぶ。`closed` を `false` にすると、折れ線になる。 */
export type CanvasPolygon = Common & Outline & FillRule & {
	type: "polygon";
	/** `[x, y]` の並び。2 つ以上必要。 */
	points: readonly (readonly [x: number, y: number])[];
	closed?: boolean;
};

/** 直線と曲線の形。`d` は SVG の path 要素の `d` 属性と同じ書き方。 */
export type CanvasPath = Common & Outline & FillRule & {
	type: "path";
	d: string;
};

/** 文字。`y` は 1 行目の上端。`x` に合わせる側を `align` で選ぶ。改行は `\n`。 */
export type CanvasText = Common & {
	type: "text";
	x: number;
	y: number;
	text: string;
	fill?: string;
	/** 省略すると、要素の `font-size`。 */
	size?: number;
	/** 100 から 900。省略すると、要素の `font-weight`。 */
	weight?: number;
	align?: "start" | "center" | "end";
};

/** 画像。指定した大きさいっぱいに伸ばす。`src` には import した画像を渡せる。 */
export type CanvasImage = Common & {
	type: "image";
	src: string;
	x: number;
	y: number;
	width: number;
	height: number;
	radius?: number;
};

export type CanvasCommand =
	| CanvasRect
	| CanvasCircle
	| CanvasEllipse
	| CanvasLine
	| CanvasPolygon
	| CanvasPath
	| CanvasText
	| CanvasImage;

export type CanvasProps = Omit<ElementProps["view"], "children"> & {
	/** 描く順に並べた命令。後のものほど手前になる。 */
	commands: readonly CanvasCommand[];
};

/** 楕円は、2 本の弧を持つ path にして Engine へ送る。 */
function plain(command: CanvasCommand): Exclude<CanvasCommand, CanvasEllipse> {
	if (command.type !== "ellipse") {
		return command;
	}

	const { x, y, radiusX, radiusY, ...rest } = command;
	const arc = `A${radiusX} ${radiusY} 0 1 0 `;

	return {
		...rest,
		type: "path",
		d: `M${x - radiusX} ${y}${arc}${x + radiusX} ${y}${arc}${x - radiusX} ${y}Z`,
	};
}

/**
 * 図形、文字、画像を座標で置く。大きさは CSS で決め、省略すると 300 × 150。
 * 中の文字は支援技術に伝わらないため、内容は `aria-label` で伝える。
 */
export const Canvas: Component<CanvasProps> = (props) => {
	const { commands, ...rest } = props;
	const sources = new Set<string>();

	for (const command of commands) {
		if (command.type === "image") {
			sources.add(command.src);
		}
	}

	// 画像の読み込みと解放は、見えない image 要素に任せる。
	const images = [...sources].map((src) =>
		jsx("image", { src, style: "display: none", "aria-hidden": true }, src));

	return jsx("canvas", {
		role: rest["aria-label"] === undefined ? undefined : "img",
		...rest,
		commands: JSON.stringify(commands.map(plain)),
		children: images,
	});
};
