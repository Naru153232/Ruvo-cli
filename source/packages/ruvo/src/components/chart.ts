// 棒、折れ線、面、点、円のグラフ。Canvas に描き、凡例、読み上げの説明、触れた位置の値を添える。
// 系列の色は CSS の `color` で決めるので、系列ごとに Canvas を重ねる。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { Canvas } from "ruvo/canvas";
import type { CanvasCommand } from "ruvo/canvas";
import { axes, bars, extent, finite, frame, lines, slices } from "ruvo/chart-shapes";
import type { ChartSeries } from "ruvo/chart-shapes";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Component, ElementProps, KeyEvent, LayoutEvent, PointerEvent, VNode,
} from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { useState } from "ruvo/state";

export type { ChartSeries } from "ruvo/chart-shapes";

export type ChartProps = ElementProps["view"] & {
	type: "bar" | "line" | "area" | "point" | "pie";
	/** 横軸の名前。円グラフでは扇形の名前。 */
	labels: readonly string[];
	/** 円グラフは最初の系列だけを描く。色は 8 系列(扇形)まで重ならない。 */
	series: readonly ChartSeries[];
	/** 描く部分の高さ(px)。省略すると 220。 */
	height?: number;
	/** 円グラフの色の境目の幅(px)。省略すると 2。0 で隙間をなくす。 */
	separatorWidth?: number;
	/** 凡例を出すか。省略すると、系列が 2 つ以上の場合と円グラフで出す。 */
	legend?: boolean;
	/** 軸、値の表示、読み上げに使う書き方。 */
	formatValue?: (value: number) => string;
	/** 値を選んだら番号を、外したら `null` を渡す。 */
	onSelect?: (index: number | null) => void;
} & Parts<"plot" | "legend" | "key" | "swatch" | "readout" | "empty">;

/** 色の数。これを超えると、色は繰り返す。 */
const COLORS = 8;
/** 読み上げの説明に全部の値を書く上限。超えたら最小と最大にする。 */
const SPOKEN = 24;

/** 目盛りと値の既定の書き方。 */
function plain(value: number): string {
	return String(Number(value.toPrecision(12)));
}

/** 値の書き方。値がないところは「-」。 */
function show(value: number | null | undefined, format: (value: number) => string): string {
	return finite(value) ? format(value) : "-";
}

/** 読み上げの説明を作る。 */
export function describe(
	labels: readonly string[], series: readonly ChartSeries[], format: (value: number) => string,
): string {
	return series.map((item) => {
		if (labels.length <= SPOKEN) {
			const points = labels.map((label, index) => `${label} ${show(item.values[index], format)}`);

			return `${item.name}: ${points.join(", ")}`;
		}

		const [min, max] = extent([item], false);

		return `${item.name}: ${labels.length}, ${format(min)} – ${format(max)}`;
	}).join(". ");
}

/** 色の class と指定の色。 */
function paint(name: string, index: number, color?: string) {
	return {
		class: `${name} ruvo-chart-c${(index % COLORS) + 1}`,
		style: color === undefined ? undefined : { color },
	};
}

/** グラフを描く。大きさは親の幅と `height` で決まる。 */
export const Chart: Component<ChartProps> = (props) => {
	const {
		type, labels, series, height = 220, separatorWidth, legend, formatValue = plain, onSelect,
		class: given, className, "aria-label": title, onLayout, ...rest
	} = props;
	const [width, setWidth] = useState(0);
	const [picked, setPicked] = useState<number | null>(null);
	const pie = type === "pie";
	const shown = pie ? series.slice(0, 1) : series;
	const count = labels.length;
	const empty = count === 0 || !shown.some((item) =>
		item.values.slice(0, count).some((value) => finite(value) && (!pie || value > 0)));
	const selected = picked !== null && picked < count ? picked : null;
	const trimmed = shown.map((item) => ({ ...item, values: item.values.slice(0, count) }));

	/** 値を選ぶ。 */
	const pick = (index: number | null): void => {
		if (index !== selected) {
			setPicked(index);
			onSelect?.(index);
		}
	};

	const size = { width: `${width}px`, height: `${height}px` };
	const layer = (name: string, commands: CanvasCommand[], index: number, color?: string): VNode =>
		jsx(Canvas, { ...paint(name, index, color), style: { ...size, color }, commands },
			`${name}-${index}`);
	const layers: VNode[] = [];
	/** 触れた位置の番号を返す。 */
	let hit: (x: number, y: number) => number | null = () => null;

	if (width > 0 && !empty && pie) {
		const parts = slices(width, height, trimmed[0]!.values, separatorWidth);

		for (const part of parts) {
			const command = selected === null || selected === part.index
				? part.command
				: { ...part.command, opacity: 0.45 };

			layers.push(layer("ruvo-chart-layer", [command], part.index));
		}

		hit = (x, y) => {
			const [dx, dy] = [x - width / 2, y - height / 2];
			const turn = (Math.atan2(dx, -dy) + Math.PI * 2) % (Math.PI * 2);
			const inside = Math.hypot(dx, dy) <= Math.min(width, height) / 2;
			const part = inside ? parts.find((item) => turn >= item.from && turn < item.to) : undefined;

			return part ? part.index : null;
		};
	} else if (width > 0 && !empty) {
		const range = extent(trimmed, type === "bar" || type === "area");
		const area = frame(width, height, count, range, formatValue);
		const grid = axes(area, labels, formatValue);

		if (selected !== null) {
			grid.push({
				type: "rect", x: area.x(selected) - area.band / 2, y: area.top,
				width: area.band, height: area.height, opacity: 0.08,
			});
		}

		layers.push(jsx(Canvas, { class: "ruvo-chart-grid", style: size, commands: grid }, "grid"));
		trimmed.forEach((item, index) => {
			const commands = type === "bar"
				? bars(area, item, index, trimmed.length)
				: lines(area, item, type as "line" | "area" | "point");

			layers.push(layer("ruvo-chart-layer", commands, index, item.color));
		});
		hit = (x) => Math.max(0, Math.min(Math.floor((x - area.left) / area.band), count - 1));
	}

	/** 選んだ値の文。 */
	const readout = (): string => {
		if (selected === null) {
			return " ";
		}

		if (pie) {
			const value = shown[0]!.values[selected];
			const total = shown[0]!.values.slice(0, count)
				.reduce((sum: number, item) => sum + (finite(item) && item > 0 ? item : 0), 0);
			const share = finite(value) && value > 0 ? ` (${Math.round((value / total) * 100)}%)` : "";

			return `${labels[selected]}: ${show(value, formatValue)}${share}`;
		}

		const values = shown.map((item) => {
			const value = show(item.values[selected], formatValue);

			return shown.length > 1 ? `${item.name} ${value}` : value;
		});

		return `${labels[selected]}: ${values.join(" / ")}`;
	};

	const names = pie ? labels : shown.map((item) => item.name);
	const keys = (legend ?? (pie || shown.length > 1)) && !empty
		? jsx("view", {
			class: "ruvo-chart-legend",
			"aria-hidden": true,
			children: names.map((name, index) => jsx("view", {
				class: "ruvo-chart-key",
				children: [
					jsx("view", paint("ruvo-chart-swatch", index, pie ? undefined : shown[index]!.color)),
					jsx("text", { children: name }),
				],
			}, index)),
		}, "legend")
		: null;
	const touch = (event: PointerEvent): void => pick(hit(event.offsetX, event.offsetY));
	const spoken = empty ? builtinLabel("noData") : describe(labels, trimmed, formatValue);

	return jsx("view", {
		...rest,
		class: ["ruvo-chart", className ?? given].filter(Boolean).join(" "),
		children: [
			empty
				? null
				: jsx("text", {
					class: "ruvo-chart-readout", "aria-live": "polite", numberOfLines: 1,
					children: readout(),
				}, "readout"),
			jsx("view", {
				class: "ruvo-chart-plot",
				style: { height: `${height}px` },
				role: "img",
				"aria-label": title ? `${title}. ${spoken}` : spoken,
				focusable: !empty,
				onLayout: (event: LayoutEvent) => {
					setWidth(Math.floor(event.width));
					onLayout?.(event);
				},
				onPointerDown: touch,
				onPointerMove: touch,
				// 指で触れた値は、離した後も残す。
				onPointerLeave: (event: PointerEvent) => {
					if (event.pointerType === "mouse") {
						pick(null);
					}
				},
				onKeyDown: (event: KeyEvent) => {
					const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];

					if (step !== undefined && !empty) {
						event.preventDefault();
						event.stopPropagation();
						pick(Math.max(0, Math.min((selected ?? (step > 0 ? -1 : count)) + step, count - 1)));
					} else if (event.key === "Escape" && selected !== null) {
						event.preventDefault();
						event.stopPropagation();
						pick(null);
					}
				},
				children: empty
					? jsx("text", { class: "ruvo-chart-empty", children: builtinLabel("noData") })
					: layers,
			}, "plot"),
			keys,
		],
	});
};

withParts(Chart, {
	plot: "ruvo-chart-plot",
	legend: "ruvo-chart-legend",
	key: "ruvo-chart-key",
	swatch: "ruvo-chart-swatch",
	readout: "ruvo-chart-readout",
	empty: "ruvo-chart-empty",
});
