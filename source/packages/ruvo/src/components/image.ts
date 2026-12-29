// 画像の部品。React Native と同じ名前の属性を、Engine の属性と CSS の宣言へ直す。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps, ImageLoadEvent } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";
import { useEffect } from "ruvo/state";

export type ImageResizeMode = "cover" | "contain" | "stretch" | "center";

export type ImageProps = Omit<ElementProps["image"], "src"> & {
	/** import した画像か https の URL。`source` を使うときは省略する。 */
	src?: string;
	/** React Native の書き方。`src` があれば `src` が勝つ。 */
	source?: string | { uri: string; width?: number; height?: number };
	/** 枠への合わせ方。CSS の `object-fit` と同じ働き。省略すると CSS に従う。 */
	resizeMode?: ImageResizeMode;
	/** 透けていない部分を、この色一色で塗る。CSS の `tint-color` と同じ。 */
	tintColor?: string;
	/** ぼかしの強さ(px)。0 より大きいときは CSS の `filter` より優先しない。 */
	blurRadius?: number;
	/** 縦横の大きさ。数値は px。 */
	width?: number | string;
	height?: number | string;
	/** 読み込みを始めるときに呼ぶ。`src` が変わるたびに呼ぶ。 */
	onLoadStart?: () => void;
	/** 成功でも失敗でも、読み込みが終わったら呼ぶ。 */
	onLoadEnd?: () => void;
};

export type ImageBackgroundProps = ImageProps & {
	/** 画像だけに当てる CSS。`style` は全体の箱に当たる。 */
	imageStyle?: ElementProps["view"]["style"];
};

/** React Native の `center` は、大きいときだけ縮める。 */
const FITS: Record<ImageResizeMode, string> = {
	cover: "cover",
	contain: "contain",
	stretch: "fill",
	center: "scale-down",
};

/** 数値は px にする。 */
function length(value: number | string): string {
	return typeof value === "number" ? `${value}px` : value;
}

/** 属性から作る宣言。後ろに置く `style` が勝つ。 */
function declarations(props: ImageProps): string {
	const { resizeMode, tintColor, blurRadius, width, height, source } = props;
	const size = typeof source === "object" ? source : undefined;
	const wide = width ?? size?.width;
	const tall = height ?? size?.height;

	return [
		wide === undefined ? "" : `width: ${length(wide)}`,
		tall === undefined ? "" : `height: ${length(tall)}`,
		resizeMode === undefined ? "" : `object-fit: ${FITS[resizeMode]}`,
		tintColor === undefined ? "" : `tint-color: ${tintColor}`,
		blurRadius !== undefined && blurRadius > 0 ? `filter: blur(${blurRadius}px)` : "",
	].filter(Boolean).join("; ");
}

/** 画像。`src` には import した画像か https の URL を渡し、内容を `alt` で伝える。 */
export const Image: Component<ImageProps> = (props) => {
	const {
		src,
		source,
		resizeMode,
		tintColor,
		blurRadius,
		width,
		height,
		style,
		onLoad,
		onError,
		onLoadStart,
		onLoadEnd,
		...rest
	} = props;
	const address = src ?? (typeof source === "string" ? source : source?.uri) ?? "";
	const extra = declarations(props);

	useEffect(() => {
		onLoadStart?.();
	}, [address]);

	return jsx("image", {
		...rest,
		src: address,
		style: extra ? [extra, styleText(style)].filter(Boolean).join("; ") : style,
		onLoad: onLoadEnd
			? (event: ImageLoadEvent) => {
				onLoad?.(event);
				onLoadEnd();
			}
			: onLoad,
		onError: onLoadEnd
			? () => {
				onError?.();
				onLoadEnd();
			}
			: onError,
	});
};

/** 画像を背景にして、子を手前に重ねる。大きさは `style` か子の中身で決まる。 */
export const ImageBackground: Component<ImageBackgroundProps> = (props) => {
	const {
		src,
		source,
		alt,
		resizeMode,
		tintColor,
		blurRadius,
		onLoad,
		onError,
		onLoadStart,
		onLoadEnd,
		imageStyle,
		children,
		style,
		width,
		height,
		...box
	} = props;
	const size = [
		"position: relative; overflow: hidden; z-index: 0",
		width === undefined ? "" : `width: ${length(width)}`,
		height === undefined ? "" : `height: ${length(height)}`,
		styleText(style),
	];
	const fill = "position: absolute; top: 0; left: 0; width: 100%; height: 100%; z-index: -1; object-fit: cover";
	const look = declarations({ resizeMode, tintColor, blurRadius });

	// 押す、無効、読み上げなどの属性は、子を含む外側の箱に渡す。
	return jsx("view", {
		...box,
		style: size.filter(Boolean).join("; "),
		children: [
			jsx(Image, {
				src,
				source,
				alt,
				onLoad,
				onError,
				onLoadStart,
				onLoadEnd,
				"aria-hidden": alt === undefined ? true : undefined,
				// `resizeMode` などは `imageStyle` より前に置く。
				style: [fill, look, styleText(imageStyle)].filter(Boolean).join("; "),
			}, "background"),
			children,
		],
	});
};
