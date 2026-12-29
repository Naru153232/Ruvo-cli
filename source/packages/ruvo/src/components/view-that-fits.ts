// 子のうち、枠に入る最初のものを見せる(ViewThatFits)。子を折り返さない大きさで順に置いて測る。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, LayoutEvent } from "ruvo/jsx-runtime";
import { useState } from "ruvo/state";

export type ViewThatFitsProps = ElementProps["view"] & {
	/** 収まるかを調べる向き。省略すると `horizontal`。`vertical` は枠の高さを指定して使う。 */
	axis?: "horizontal" | "vertical";
};

type Fit = {
	/** 枠の大きさ(調べる向き)。 */
	room: number;
	/**
	 * 測った子の大きさ。番号は子の順。枠の大きさによらないので、枠が変わっても残す。
	 * 大きさは変わったときだけ知らされるので、子が増えても捨てない。
	 */
	sizes: Record<number, number>;
};

/** 子を一列にして、出さない値を除く。 */
function candidates(children: Child): Child[] {
	return [children].flat(Infinity as 1)
		.filter((child) => child !== null && child !== undefined && typeof child !== "boolean");
}

/** 大きさが分からないか、枠に入る最初の子の番号。どれも入らなければ最後。 */
export function pick(fit: Fit, count: number): number {
	for (let index = 0; index < count - 1; index++) {
		const size = fit.sizes[index];

		// 配置の端数で、ちょうどの子を外さない。
		if (size === undefined || fit.room <= 0 || size <= fit.room + 0.5) {
			return index;
		}
	}

	return count - 1;
}

/**
 * 大きい順に子を書くと、枠に入る最初のものを見せる。
 * 選ばない子も、見えない場所に作ったまま測る。中身の大きさが変わったら選び直す。
 */
export const ViewThatFits: Component<ViewThatFitsProps> = (props) => {
	const { axis = "horizontal", children, onLayout, class: given, className, ...rest } = props;
	const [fit, setFit] = useState<Fit>({ room: 0, sizes: {} });
	const list = candidates(children);
	const chosen = pick(fit, list.length);
	const horizontal = axis === "horizontal";

	/** 子の大きさを覚える。 */
	const measure = (index: number, size: number): void => {
		setFit((now) => (now.sizes[index] === size
			? now
			: { room: now.room, sizes: { ...now.sizes, [index]: size } }));
	};

	/** 1 つの候補。選んでも選ばなくても同じ要素にして、中の状態を保つ。 */
	const candidate = (child: Child, index: number): Child => {
		const isShown = index === chosen;
		// 最後の子は、ほかに替えがないので枠に合わせて縮める。
		const last = isShown && index === list.length - 1;
		const slot = isShown ? "ruvo-fits-slot" : "ruvo-fits-hidden";

		return jsx("view", {
			class: last ? `${slot} ruvo-fits-last` : slot,
			"aria-hidden": !isShown,
			pointerEvents: isShown ? undefined : "none",
			children: jsx("view", {
				class: last ? "ruvo-fits-item ruvo-fits-last" : "ruvo-fits-item",
				onLayout: (event: LayoutEvent) => measure(
					index, horizontal ? event.width : event.height,
				),
				children: child,
			}),
		}, index);
	};

	return jsx("view", {
		...rest,
		class: [`ruvo-fits ruvo-fits-${axis}`, className ?? given].filter(Boolean).join(" "),
		onLayout: (event: LayoutEvent) => {
			const room = horizontal ? event.width : event.height;

			setFit((now) => (now.room === room ? now : { ...now, room }));
			onLayout?.(event);
		},
		children: list.map(candidate),
	});
};
