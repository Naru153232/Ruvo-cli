// 並んだ選択肢、増減のボタン、ページの点。値はアプリが持ち、部品は表示と通知だけをする。
// iOS、macOS では OS の部品を使い、ほかの環境では Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { ClickEvent, Component, ElementProps, KeyEvent, VNode } from "ruvo/jsx-runtime";
import { nativeControl, ownStyle } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { styleText } from "ruvo/props";

type ViewProps = Omit<ElementProps["view"], "children" | "onPress" | "onClick">;

/** 選択肢。文字だけなら、それが値にもなる。 */
export type Segment = string | { value: string; label: string };

export type SegmentedControlProps = ViewProps & NativeChoice & {
	options: readonly Segment[];
	value: string;
	onChange?: (value: string) => void;
	/** 選んでいる面の色。 */
	color?: string;
} & Parts<"segment" | "label" | "thumb">;

export type StepperProps = ViewProps & NativeChoice & {
	value: number;
	/** 省略すると限りなし。 */
	min?: number;
	max?: number;
	/** 一度に変える量。省略すると 1。 */
	step?: number;
	onChange?: (value: number) => void;
} & Parts<"button" | "line">;

export type PageControlProps = ViewProps & NativeChoice & {
	/** ページの数。 */
	count: number;
	/** 今のページ。0 から数える。 */
	index: number;
	/** 点を押して移るページを受け取る。省略すると、表示だけになる。 */
	onChange?: (index: number) => void;
	/** 今のページの点の色。 */
	color?: string;
	/** ほかの点の色。 */
	trackColor?: string;
} & Parts<"dot">;

/** 部品のクラスを、アプリのクラスの前に付ける。 */
function names(own: string, props: { class?: string; className?: string }): string {
	return [own, props.className ?? props.class].filter(Boolean).join(" ");
}

/** 部品の宣言の後ろに、アプリの `style` を足す。 */
function withSize(size: Record<string, string> | undefined, style: ViewProps["style"]) {
	return size ? [styleText(size), styleText(style)].filter(Boolean).join("; ") : style;
}

/** 横に並べた選択肢から1つを選ぶ。 */
export const SegmentedControl: Component<SegmentedControlProps> = (props) => {
	const {
		options, value, onChange, color, native, disabled, class: given, className, style, ...rest
	} = props;
	const items = options.map((item) =>
		typeof item === "string" ? { value: item, label: item } : item);
	const chosen = items.findIndex((item) => item.value === value);
	const choose = (index: number): void => {
		const item = items[index];

		if (item && index !== chosen && !disabled) {
			onChange?.(item.value);
		}
	};
	const system = nativeControl(native, "segments", {
		value: chosen < 0 ? undefined : chosen,
		items: items.map((item) => item.label),
		disabled: disabled === true,
		tint: color,
	}, (event) => {
		if (event.value !== undefined) {
			choose(event.value);
		}
	});

	const segments = items.map((item, index): VNode => jsx("view", {
		class: index === chosen ? "ruvo-segment ruvo-checked" : "ruvo-segment",
		role: "radio",
		"aria-checked": index === chosen,
		disabled,
		onPress: () => choose(index),
		children: [
			// 選んだ面は、文字の後ろで薄く現れる。
			jsx("view", {
				class: "ruvo-segments-thumb",
				style: color === undefined ? undefined : { "background-color": color },
			}),
			jsx("text", { class: "ruvo-segment-label", children: item.label }),
		],
	}, item.value));

	return jsx("view", {
		role: "radiogroup",
		disabled,
		...rest,
		...system?.props,
		class: names("ruvo-segments", { class: given, className }),
		style: withSize(system?.size, style),
		children: segments,
	});
};

/** 小数点より後ろの桁数を返す。 */
function decimals(value: number): number {
	const [digits = "", exponent = "0"] = String(value).split("e");

	return Math.max((digits.split(".")[1]?.length ?? 0) - Number(exponent), 0);
}

/** 減らすボタンと増やすボタン。値の表示は含まない。 */
export const Stepper: Component<StepperProps> = (props) => {
	const {
		value, min = -Infinity, max = Infinity, step = 1, onChange, native, disabled,
		class: given, className, style, onKeyDown, ...rest
	} = props;
	const unit = step > 0 ? step : 1;
	const digits = Math.min(Math.max(decimals(value), decimals(unit)), 100);
	const move = (by: number): void => {
		// 0.1 の足し算で 0.30000000000000004 にならないよう、刻みの桁に丸める。
		const next = Math.min(Math.max(Number((value + by * unit).toFixed(digits)), min), max);

		if (next !== value && !disabled) {
			onChange?.(next);
		}
	};
	const system = nativeControl(native, "stepper", {
		atMin: value <= min,
		atMax: value >= max,
		disabled: disabled === true,
	}, (event) => {
		if (event.value !== undefined) {
			move(event.value);
		}
	});

	const button = (text: string, by: number, blocked: boolean): VNode => jsx("view", {
		class: "ruvo-stepper-button",
		disabled: disabled || blocked,
		onPress: () => move(by),
		children: jsx("text", { children: text }),
	});

	return jsx("view", {
		role: "spinbutton",
		"aria-valuenow": value,
		"aria-valuemin": Number.isFinite(min) ? min : undefined,
		"aria-valuemax": Number.isFinite(max) ? max : undefined,
		disabled,
		...rest,
		...system?.props,
		class: names("ruvo-stepper", { class: given, className }),
		style: withSize(system?.size, style),
		onKeyDown: (event: KeyEvent) => {
			onKeyDown?.(event);

			const by = event.key === "ArrowUp" ? 1 : event.key === "ArrowDown" ? -1 : 0;

			if (by !== 0) {
				event.preventDefault();
				move(by);
			}
		},
		children: [
			button("−", -1, value <= min),
			jsx("view", { class: "ruvo-stepper-line" }),
			button("＋", 1, value >= max),
		],
	});
};

/** 何枚目のページかを点で示す。 */
export const PageControl: Component<PageControlProps> = (props) => {
	const {
		count, index, onChange, color, trackColor, native, disabled,
		class: given, className, style, ...rest
	} = props;
	const total = Math.max(Math.floor(count) || 0, 0);
	const choose = (next: number): void => {
		if (next !== index && next >= 0 && next < total && !disabled) {
			onChange?.(next);
		}
	};
	const system = nativeControl(native, "pages", {
		value: index,
		items: Array.from({ length: total }, () => ""),
		disabled: disabled === true || onChange === undefined,
		tint: color,
		track: trackColor,
	}, (event) => {
		if (event.value !== undefined) {
			choose(event.value);
		}
	});

	const dots = Array.from({ length: total }, (_, at) => {
		const fill = at === index ? color : trackColor;

		return jsx("view", {
			class: at === index ? "ruvo-page-dot ruvo-checked" : "ruvo-page-dot",
			style: ownStyle(fill === undefined ? {} : { "background-color": fill }),
			onPress: onChange === undefined ? undefined : (event: ClickEvent) => {
				event.stopPropagation();
				choose(at);
			},
		}, at);
	});

	return jsx("view", {
		role: "slider",
		"aria-valuemin": 1,
		"aria-valuemax": total,
		"aria-valuenow": index + 1,
		disabled,
		...rest,
		...system?.props,
		class: names("ruvo-page-dots", { class: given, className }),
		style: withSize(system?.size, style),
		children: dots,
	});
};

withParts(SegmentedControl, {
	segment: "ruvo-segment",
	label: "ruvo-segment-label",
	thumb: "ruvo-segments-thumb",
}, true);
withParts(Stepper, { button: "ruvo-stepper-button", line: "ruvo-stepper-line" }, true);
withParts(PageControl, { dot: "ruvo-page-dot" }, true);
