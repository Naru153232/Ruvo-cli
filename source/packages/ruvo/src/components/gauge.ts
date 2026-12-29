// 量が範囲のどこにあるかを、棒か弧で示す計器。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { arc } from "ruvo/controls";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { styleText } from "ruvo/props";

type ViewProps = Omit<ElementProps["view"], "children">;

export type GaugeProps = ViewProps & NativeChoice & {
	value: number;
	/** 省略すると 0 と 1。 */
	min?: number;
	max?: number;
	variant?: "linear" | "circular";
	/** 何の量かを示す文字。読み上げにも使う。 */
	label?: string;
	/** 今の値を表す文字。 */
	currentValueLabel?: string;
	/**
	 * 塗る色。配列は段階の色で、範囲を等分して、値がある段の色で塗る。
	 * 配列を指定すると Ruvo が描く。
	 */
	color?: string | readonly string[];
} & Parts<"dial" | "fill" | "value" | "label">;

/** 弧は左下から右下まで、4分の3周。 */
const FROM = 0.625;
const SWEEP = 0.75;
const TRACK = "rgba(118, 118, 128, 0.24)";

/** 72px の弧と、中央の文字。 */
function dial(part: number, color: string, text: string | undefined): string {
	const line = { type: "path", lineWidth: 8, cap: "round" };

	return JSON.stringify([
		{ ...line, d: arc(36, 30, FROM, SWEEP), stroke: TRACK },
		...(part > 0 ? [{ ...line, d: arc(36, 30, FROM, SWEEP * part), stroke: color }] : []),
		...(text === undefined
			? []
			: [{ type: "text", x: 36, y: 27, text, size: 15, weight: 600, align: "center" }]),
	]);
}

/** 量を示す。 */
export const Gauge: Component<GaugeProps> = (props) => {
	const {
		value, min = 0, max = 1, variant = "linear", label, currentValueLabel, color = "#2563eb",
		native, class: given, className, ...rest
	} = props;
	const span = max > min ? max - min : 1;
	const now = Number.isFinite(value) ? Math.min(Math.max(value, min), min + span) : min;
	const part = (now - min) / span;
	const steps = typeof color === "string" ? [color] : color;
	const fill = steps[Math.min(Math.floor(part * steps.length), steps.length - 1)] ?? "#2563eb";
	const isCircle = variant === "circular";
	// 段階の色は OS の部品で表せない。
	const system = nativeControl(typeof color === "string" ? native : false, "gauge", {
		variant: isCircle ? "circular" : "",
		value: part,
		tint: props.color === undefined ? undefined : fill,
	});

	const visual = jsx("view", {
		...system?.props,
		class: [
			isCircle ? "ruvo-gauge ruvo-gauge-circular" : "ruvo-gauge",
			system && "ruvo-native-size",
		].filter(Boolean).join(" "),
		style: system ? styleText(system.size) : undefined,
		children: isCircle
			// OS の部品は中の文字を隠すので、そのときは文字を下に出す。
			? jsx("canvas", {
				class: "ruvo-gauge-dial",
				commands: dial(part, fill, system ? undefined : currentValueLabel),
			})
			: jsx("view", {
				class: "ruvo-gauge-fill",
				style: { width: `${part * 100}%`, "background-color": fill },
			}),
	});
	const text = (kind: string, content: string | undefined): VNode | null =>
		content === undefined ? null : jsx("text", {
			class: `ruvo-gauge-${kind}`, children: content,
		});
	const below = !isCircle || system ? text("value", currentValueLabel) : null;

	return jsx("view", {
		role: "progressbar",
		"aria-label": label,
		"aria-valuemin": min,
		"aria-valuemax": min + span,
		"aria-valuenow": now,
		"aria-valuetext": currentValueLabel,
		...rest,
		class: [
			isCircle ? "ruvo-gauge-group ruvo-gauge-centered" : "ruvo-gauge-group",
			className ?? given,
		].filter(Boolean).join(" "),
		children: isCircle
			? [visual, below, text("label", label)]
			: [text("label", label), visual, below],
	});
};

withParts(Gauge, {
	dial: "ruvo-gauge-dial",
	fill: "ruvo-gauge-fill",
	value: "ruvo-gauge-value",
	label: "ruvo-gauge-label",
}, true);
