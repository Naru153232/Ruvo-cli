// グラフの目盛りと図形の計算。画面の状態を持たず、`ruvo/chart` だけが使う。
import type { CanvasCommand } from "ruvo/canvas";

export type ChartSeries = {
	name: string;
	/** `labels` と同じ順の値。`null` は値がないところ。 */
	values: readonly (number | null)[];
	/** 省略すると、順番ごとに決まった色。 */
	color?: string;
};

/** 描く場所。軸の文字の分を除いた内側。 */
export type Plot = { left: number; top: number; width: number; height: number };

/** 軸と区画の大きさ。 */
export type Frame = Plot & {
	ticks: readonly number[];
	/** 値を縦の位置にする。 */
	y: (value: number) => number;
	/** 番号を、その区画の中央の横の位置にする。 */
	x: (index: number) => number;
	/** 1 区画の幅。 */
	band: number;
};

/** 軸の文字の大きさ(px)。 */
export const TEXT = 11;
/** 棒の太さの上限と、隣の棒との隙間。 */
const BAR = 24;
const GAP = 2;

/** 描ける値だけを通す。 */
export function finite(value: unknown): value is number {
	return typeof value === "number" && Number.isFinite(value);
}

/** 文字の幅の見積もり。全角は文字の大きさ、ほかはその 6 割にする。 */
export function textWidth(text: string): number {
	let width = 0;

	for (const character of text) {
		width += character.codePointAt(0)! > 0x2e7f ? TEXT : TEXT * 0.6;
	}

	return width;
}

/** 範囲を含む、区切りのよい目盛り。値が 1 種類でも幅を持たせる。 */
export function niceTicks(min: number, max: number, count = 4): number[] {
	let [low, high] = [Math.min(min, max), Math.max(min, max)];

	if (low === high) {
		const half = Math.abs(low) / 2 || 1;

		[low, high] = [low === 0 ? 0 : low - half, high + half];
	}

	const rough = (high - low) / count;
	const power = 10 ** Math.floor(Math.log10(rough));
	const step = [1, 2, 2.5, 5, 10].find((unit) => unit * power >= rough)! * power;
	const first = Math.floor(low / step);
	const last = Math.ceil(high / step);

	// 掛けて作ると端数が出るので、丸めて目盛りの文字を短くする。
	return Array.from({ length: last - first + 1 }, (_, index) =>
		Number(((first + index) * step).toPrecision(12)));
}

/** 値の範囲。棒と面は 0 を含める。 */
export function extent(series: readonly ChartSeries[], fromZero: boolean): [number, number] {
	let min = fromZero ? 0 : Infinity;
	let max = fromZero ? 0 : -Infinity;

	for (const item of series) {
		for (const value of item.values) {
			if (finite(value)) {
				min = Math.min(min, value);
				max = Math.max(max, value);
			}
		}
	}

	return min > max ? [0, 1] : [min, max];
}

/** 大きさと目盛りから、軸を置く。 */
export function frame(
	width: number, height: number, count: number, range: [number, number],
	format: (value: number) => string,
): Frame {
	const ticks = niceTicks(range[0], range[1]);
	const left = Math.ceil(Math.max(...ticks.map((tick) => textWidth(format(tick))))) + 8;
	const plot = { left, top: 8, width: Math.max(width - left - 4, 1), height: Math.max(height - 28, 1) };
	const [low, high] = [ticks[0]!, ticks[ticks.length - 1]!];
	const band = plot.width / Math.max(count, 1);

	return {
		...plot,
		ticks,
		band,
		x: (index) => plot.left + band * (index + 0.5),
		y: (value) => plot.top + plot.height * (1 - (value - low) / (high - low)),
	};
}

/** 目盛りの線と、軸の文字。文字の重なる横の名前は間引く。 */
export function axes(
	area: Frame, labels: readonly string[], format: (value: number) => string,
): CanvasCommand[] {
	const commands: CanvasCommand[] = [];
	const right = area.left + area.width;

	for (const tick of area.ticks) {
		const y = area.y(tick);

		commands.push({
			type: "line", x1: area.left, y1: y, x2: right, y2: y,
			opacity: tick === 0 ? 0.45 : 0.15,
		}, {
			type: "text", x: area.left - 6, y: y - TEXT * 0.65, text: format(tick), align: "end",
			size: TEXT, opacity: 0.7,
		});
	}

	const widest = labels.reduce((most, label) => Math.max(most, textWidth(label)), 0);
	const every = Math.max(Math.ceil((widest + 6) / area.band), 1);

	for (let index = 0; index < labels.length; index += every) {
		commands.push({
			type: "text", x: area.x(index), y: area.top + area.height + 6, text: labels[index]!,
			align: "center", size: TEXT, opacity: 0.7,
		});
	}

	return commands;
}

/** 値の側の角だけを丸めた棒。 */
function column(x: number, width: number, base: number, end: number): string {
	const radius = Math.min(4, width / 2, Math.abs(base - end));
	const toward = end < base ? 1 : -1;
	const corner = end + radius * toward;

	return `M${x} ${base}L${x} ${corner}Q${x} ${end} ${x + radius} ${end}`
		+ `L${x + width - radius} ${end}Q${x + width} ${end} ${x + width} ${corner}`
		+ `L${x + width} ${base}Z`;
}

/** 系列 `at` の棒。系列は区画の中に横へ並べる。 */
export function bars(
	area: Frame, series: ChartSeries, at: number, total: number,
): CanvasCommand[] {
	const group = Math.min(area.band * 0.8, total * BAR + (total - 1) * GAP);
	const width = Math.max((group - (total - 1) * GAP) / total, 1);
	const start = -group / 2 + at * (width + GAP);

	return series.values.flatMap((value, index): CanvasCommand[] =>
		finite(value)
			? [{ type: "path", d: column(area.x(index) + start, width, area.y(0), area.y(value)) }]
			: []);
}

/** 値のない所で分けた、点の並び。 */
function runs(area: Frame, values: ChartSeries["values"]): [number, number][][] {
	const found: [number, number][][] = [[]];

	values.forEach((value, index) => {
		if (finite(value)) {
			found[found.length - 1]!.push([area.x(index), area.y(value)]);
		} else {
			found.push([]);
		}
	});

	return found.filter((run) => run.length > 0);
}

/** 折れ線、面、点。点が少ない折れ線には印も付ける。 */
export function lines(
	area: Frame, series: ChartSeries, type: "line" | "area" | "point",
): CanvasCommand[] {
	const commands: CanvasCommand[] = [];

	for (const run of runs(area, series.values)) {
		if (run.length > 1 && type === "area") {
			const base = area.y(0);

			commands.push({
				type: "polygon",
				points: [[run[0]![0], base], ...run, [run[run.length - 1]![0], base]],
				fill: "currentColor",
				opacity: 0.15,
			});
		}

		if (run.length > 1 && type !== "point") {
			commands.push({
				type: "polygon", points: run, closed: false, stroke: "currentColor", lineWidth: 2,
				join: "round", cap: "round",
			});
		}

		if (type === "point" || series.values.length <= 30 || run.length === 1) {
			commands.push(...run.map(([x, y]): CanvasCommand => ({ type: "circle", x, y, radius: 4 })));
		}
	}

	return commands;
}

/** 円グラフの扇形。0 以下の値は描かない。扇形の番号は値の番号。 */
export function slices(
	width: number, height: number, values: ChartSeries["values"],
): { index: number; share: number; command: CanvasCommand; from: number; to: number }[] {
	const sizes = values.map((value) => (finite(value) && value > 0 ? value : 0));
	const total = sizes.reduce((sum, value) => sum + value, 0);
	const [cx, cy] = [width / 2, height / 2];
	const radius = Math.max(Math.min(width, height) / 2 - 4, 1);
	const count = sizes.filter((value) => value > 0).length;
	const gap = count > 1 ? 2 / radius : 0;
	const at = (angle: number) =>
		`${cx + radius * Math.sin(angle)} ${cy - radius * Math.cos(angle)}`;
	let turned = 0;

	return sizes.flatMap((size, index) => {
		if (size === 0) {
			return [];
		}

		const share = size / total;
		const [from, to] = [turned, turned + share * Math.PI * 2];
		const sweep = Math.max(to - from - gap, 0.001);
		const start = from + gap / 2;
		const command: CanvasCommand = count === 1
			? { type: "circle", x: cx, y: cy, radius }
			: {
				type: "path",
				d: `M${cx} ${cy}L${at(start)}A${radius} ${radius} 0 ${sweep > Math.PI ? 1 : 0} 1 `
					+ `${at(start + sweep)}Z`,
			};

		turned = to;

		return [{ index, share, command, from, to }];
	});
}
