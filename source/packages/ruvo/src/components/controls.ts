// 仕様書12章のフォームと進行状況の部品。状態はアプリが持ち、部品は表示と通知だけをする。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { nativeControl } from "ruvo/native-control";
import type { ControlEvent, NativeChoice } from "ruvo/native-control";
import { styleText } from "ruvo/props";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Component,
	ElementProps,
	KeyEvent,
	PointerEvent,
	Style,
	VNode,
} from "ruvo/jsx-runtime";
import { useEffect, useRef, useState } from "ruvo/state";

type ViewProps = ElementProps["view"];

/** 選んでいるかは、`checked` か React Native の名前の `value` で渡す。 */
type Checked = { checked: boolean; value?: never } | { value: boolean; checked?: never };

/** 押したときの通知は `onChange` だけなので、`onPress` と `onClick` は指定できない。 */
export type ToggleProps = Omit<ViewProps, "onPress" | "onClick"> & Checked & NativeChoice & {
	/** 利用者が押したときに、次の状態を受け取る。 */
	onChange?: (checked: boolean) => void;
	/** `onChange` と同じ。React Native の名前。 */
	onValueChange?: (checked: boolean) => void;
	/** 選んでいるときの印の色。 */
	color?: string;
} & Parts<"mark" | "knob">;

export type SwitchProps = ToggleProps & {
	/** 切っているとき(`false`)と入れているとき(`true`)の、下の帯の色。 */
	trackColor?: { false?: string; true?: string };
	/** つまみの色。 */
	thumbColor?: string;
} & Parts<"mark" | "knob">;

export type IconProps = Omit<ElementProps["image"], "alt" | "size"> & {
	/** 縦横の大きさ(px)。 */
	size?: number;
	/** 読み上げる名前。省略すると飾りとして扱う。 */
	label?: string;
	/** 絵柄を塗る色。省略すると画像の色のまま。 */
	color?: string;
};

/** 数値の範囲と候補の一覧の、どちらの指定でも使う props。 */
type SliderCommon<T> = ViewProps & NativeChoice & Parts<"track" | "fill" | "thumb"> & {
	value: T;
	onChange?: (value: T) => void;
	/** `onChange` と同じ。 */
	onValueChange?: (value: T) => void;
	/** 押す、ドラッグする、キーで変える操作を始めた。 */
	onSlidingStart?: (value: T) => void;
	/** 操作を終えた。最後の値を受け取る。 */
	onSlidingComplete?: (value: T) => void;
	/** 利用者が選べる下限と上限。棒の長さは全体のまま。 */
	lowerLimit?: T;
	upperLimit?: T;
	/** 右端を下限にする。 */
	inverted?: boolean;
	/** つまみより下限側の帯の色。 */
	minimumTrackTintColor?: string;
	/** つまみより上限側の帯の色。 */
	maximumTrackTintColor?: string;
	thumbTintColor?: string;
};

export type SliderProps = SliderCommon<number> & {
	values?: never;
	min?: number;
	max?: number;
	/** `min` と `max` の React Native での名前。両方あれば `min` と `max` を使う。 */
	minimumValue?: number;
	maximumValue?: number;
	step?: number;
};

/** `values` の中から1つを選ぶ。候補は左から順に同じ間隔で並ぶ。 */
export type SliderValuesProps<T extends string | number = string> = SliderCommon<T> & {
	values: readonly T[];
	min?: never;
	max?: never;
	minimumValue?: never;
	maximumValue?: never;
	step?: never;
};

export type ProgressProps = ViewProps & NativeChoice & {
	/** 0 から `max` の値。 */
	value?: number;
	max?: number;
	/** 0 から 1 の割合。`value` がないときに使う。 */
	progress?: number;
	/** 終わった割合を示さず、棒を動かし続ける。 */
	indeterminate?: boolean;
	/** 棒の色。 */
	color?: string;
	/** 下の帯の色。 */
	trackColor?: string;
	/** `circular` は、割合を円で示す。 */
	variant?: "linear" | "circular";
} & Parts<"bar" | "ring">;

export type SpinnerProps = Omit<ViewProps, "size"> & NativeChoice & {
	/** `"small"` は 24px(省略時)、`"large"` は 36px。数値は px。 */
	size?: "small" | "large" | number;
	/** 回る線の色。省略すると青。 */
	color?: string;
	/** `false` で止める。 */
	animating?: boolean;
	/** 止めている間は隠す。省略すると `true`。場所は空けたままにする。 */
	hidesWhenStopped?: boolean;
} & Parts<"ring">;

export type SkeletonProps = ViewProps & {
	/** 横幅。数値は px。省略すると親の幅。 */
	width?: number | string;
	/** 1本の高さ。省略すると 16px。 */
	height?: number | string;
	/** 角の丸み(px)。丸い形は幅と高さの半分にする。 */
	radius?: number;
	/** 文字の行のように並べる本数。最後の行は短くする。 */
	lines?: number;
	/** 面の色。 */
	color?: string;
	/** `false` で点滅を止める。 */
	animated?: boolean;
};

/** 部品が決める宣言の後ろにアプリの `style` を足して、アプリの指定を優先する。 */
function merge(own: Record<string, string | number>, style: Style | undefined): Style | undefined {
	if (Object.keys(own).length === 0) {
		return style;
	}

	return typeof style === "string" ? `${styleText(own)}; ${style}` : { ...own, ...style };
}

/** 既定のクラスをアプリのクラスの前に付けて View を作る。 */
function view(name: string, props: ViewProps): VNode {
	const { class: given, className, ...rest } = props;
	const names = [name, className ?? given].filter(Boolean).join(" ");

	const { key, ...attributes } = rest;

	return jsx("view", { ...attributes, class: names }, key);
}

/** 印と中身を持つ、押して切り替える部品を作る。 */
function toggle(role: "checkbox" | "radio" | "switch", props: SwitchProps): VNode {
	const {
		checked: given,
		value,
		onChange,
		onValueChange,
		color,
		trackColor,
		thumbColor,
		native,
		children,
		...rest
	} = props;
	const checked = given ?? value ?? false;
	const toggled = (): void => {
		// 選択中のラジオボタンは、押しても解除しない。
		if (role === "radio" && checked) {
			return;
		}

		onChange?.(!checked);
		onValueChange?.(!checked);
	};
	const system = nativeControl(native, role, {
		value: checked ? 1 : 0,
		disabled: rest.disabled === true,
		tint: role === "switch" ? (trackColor?.true ?? color) : color,
		track: trackColor?.false,
		thumb: thumbColor,
	}, (event: ControlEvent) => {
		if (event.value !== undefined && (event.value >= 0.5) !== checked) {
			toggled();
		}
	});
	const markStyle: Record<string, string> = { ...system?.size };
	const knobStyle: Record<string, string> = {};

	if (role === "switch") {
		const track = checked ? (trackColor?.true ?? color) : trackColor?.false;

		if (track !== undefined) {
			markStyle["background-color"] = track;
		}

		if (thumbColor !== undefined) {
			knobStyle["background-color"] = thumbColor;
		}
	} else if (checked && color !== undefined) {
		markStyle["border-color"] = color;

		if (role === "checkbox") {
			markStyle["background-color"] = color;
		} else {
			knobStyle["background-color"] = color;
		}
	}

	// 印の中の要素は、チェックの形やスイッチのつまみになる。
	const knob = view(`ruvo-${role}-knob`, { style: merge(knobStyle, undefined) });
	// 入れると前の余りが伸びて、つまみを反対の端へ滑らせる。文字の向きが逆でも同じに動く。
	const space = role === "switch" ? view("ruvo-switch-space", {}) : null;
	const mark = view(`ruvo-${role}-mark`, {
		"aria-hidden": true,
		...system?.props,
		style: merge(markStyle, undefined),
		children: [space, knob],
	});
	const name = checked ? `ruvo-${role} ruvo-checked` : `ruvo-${role}`;

	// `checked` は型にない属性で、CSS の `:checked` が参照する。
	const state = { role, checked, "aria-checked": checked };

	return view(name, {
		...state,
		...rest,
		onPress: toggled,
		children: [mark, children],
	});
}

/** 選ぶ、外すを切り替える。 */
export const Checkbox: Component<ToggleProps> = (props) => toggle("checkbox", props);

/** いくつかの中から1つを選ぶ。 */
export const Radio: Component<ToggleProps> = (props) => toggle("radio", props);

/** 設定の入り切りを切り替える。 */
export const Switch: Component<SwitchProps> = (props) => toggle("switch", props);

/** 全体のうち終わった割合を棒で示す。 */
export const Progress: Component<ProgressProps> = (props) => {
	const {
		value, max = 1, progress, indeterminate, color, trackColor, native, variant, style, ...rest
	} = props;
	const limit = Number.isFinite(max) && max > 0 ? max : 1;
	const given = value ?? (progress ?? 0) * limit;
	const now = Number.isFinite(given) ? Math.min(Math.max(given, 0), limit) : 0;
	const bar: Record<string, string> = indeterminate ? {} : { width: `${(now / limit) * 100}%` };

	if (color !== undefined) {
		bar["background-color"] = color;
	}

	const range = indeterminate
		? {}
		: { "aria-valuemin": 0, "aria-valuemax": limit, "aria-valuenow": now };

	if (variant === "circular") {
		// 割合が分からない間の OS の部品は形が違うので、`native` を指定したときだけ使う。
		const circle = nativeControl(indeterminate && native !== true ? false : native, "ring", {
			value: indeterminate ? undefined : now / limit,
			tint: color,
			track: trackColor,
		});
		// 割合が分からない間は、Spinner と同じく4分の1の弧を回す。
		const spins = indeterminate && !circle;

		return view("ruvo-ring", {
			role: "progressbar",
			// 割合が分からない間は、値を伝えない。
			...range,
			...rest,
			...circle?.props,
			style: merge({ ...circle?.size }, style),
			children: jsx("canvas", {
				class: spins ? "ruvo-ring-canvas ruvo-ring-indeterminate" : "ruvo-ring-canvas",
				commands: circleRing(indeterminate ? 0.25 : now / limit, color, trackColor),
			}),
		});
	}

	const system = nativeControl(native, "progress", {
		value: indeterminate ? undefined : now / limit,
		tint: color,
		track: trackColor,
	});
	const own: Record<string, string> = { ...system?.size };

	if (trackColor !== undefined) {
		own["background-color"] = trackColor;
	}

	// OS の部品が動くので、Ruvo の棒は動かさず、描き直しを続けない。
	const moves = system ? "ruvo-progress-still" : "ruvo-progress-indeterminate";

	return view("ruvo-progress", {
		role: "progressbar",
		// 割合が分からない間は、値を伝えない。
		...range,
		...rest,
		...system?.props,
		style: merge(own, style),
		children: view(
			indeterminate ? `ruvo-progress-bar ${moves}` : "ruvo-progress-bar",
			{ style: merge(bar, undefined) },
		),
	});
};

/**
 * 円弧の SVG の道順。`from` は真上から時計回りに数える割合、`sweep` は描く割合 (1 未満)。
 */
export function arc(middle: number, radius: number, from: number, sweep: number): string {
	const point = (turn: number): string => {
		const angle = turn * 2 * Math.PI;

		return `${middle + radius * Math.sin(angle)} ${middle - radius * Math.cos(angle)}`;
	};

	return `M${point(from)}A${radius} ${radius} 0 ${sweep > 0.5 ? 1 : 0} 1 ${point(from + sweep)}`;
}

/** 輪の下地の色。アプリの CSS は `--ruvo-track-color` で変える。 */
const RING_TRACK = "var(--ruvo-track-color, rgba(118, 118, 128, 0.24))";

/** 36px の輪と、真上から割合だけ進んだ弧。 */
function circleRing(part: number, color = "currentColor", track = RING_TRACK): string {
	const base = { type: "circle", x: 18, y: 18, radius: 16, lineWidth: 4 };
	const under = { ...base, stroke: track };
	const over = part >= 1
		? { ...base, stroke: color }
		: { type: "path", d: arc(18, 16, 0, part), stroke: color, lineWidth: 4, cap: "round" };

	return JSON.stringify(part > 0 ? [under, over] : [under]);
}

/** 灰色の輪の上に、青い4分の1の弧を描く。部品ごと回して使う。 */
function spinnerRing(length: number, color = "currentColor", track = RING_TRACK): string {
	const middle = length / 2;
	const lineWidth = Math.max(length / 8, 2);
	const radius = Math.max(middle - lineWidth / 2, 0);

	return JSON.stringify([
		{ type: "circle", x: middle, y: middle, radius, stroke: track, lineWidth },
		{ type: "path", d: arc(middle, radius, 0, 0.25), stroke: color, lineWidth, cap: "round" },
	]);
}

/** 終わりの分からない処理中を示す。`aria-label` で内容を伝える。 */
export const Spinner: Component<SpinnerProps> = (props) => {
	const {
		size = "small", color, animating = true, hidesWhenStopped = true, native, style, ...rest
	} = props;
	const length = size === "small" ? 24 : size === "large" ? 36 : Math.max(size, 0);
	const box: Record<string, string> = { width: `${length}px`, height: `${length}px` };
	// OS の部品は形が違うので、`native` を指定したときだけ使う。止めたまま見せるときも使わない。
	const system = animating && native === true
		? nativeControl(native, "spinner", { tint: color })
		: undefined;

	if (!animating) {
		box.animation = "none";

		if (hidesWhenStopped) {
			box.visibility = "hidden";
		}
	}

	return view(system ? "ruvo-spinner ruvo-spinner-still" : "ruvo-spinner", {
		role: "progressbar",
		"aria-hidden": !animating && hidesWhenStopped ? true : undefined,
		...rest,
		...system?.props,
		style: merge(box, style),
		children: jsx("canvas", {
			class: "ruvo-spinner-ring",
			style: { width: `${length}px`, height: `${length}px` },
			commands: spinnerRing(length, color),
		}),
	});
};

/** 読み込み中の内容の形を、点滅する面で先に示す。飾りなので読み上げない。 */
export const Skeleton: Component<SkeletonProps> = (props) => {
	const { width, height, radius, lines = 1, color, animated = true, style, ...rest } = props;
	const box: Record<string, string | number> = {};

	// 指定がない大きさは default.css が決め、アプリの CSS で変えられる。
	if (height !== undefined) {
		box.height = px(height);
	}

	if (width !== undefined) {
		box.width = px(width);
	}

	if (radius !== undefined) {
		box["border-radius"] = px(radius);
	}

	if (color !== undefined) {
		box["background-color"] = color;
	}

	if (!animated) {
		box.animation = "none";
	}

	if (lines <= 1) {
		return view("ruvo-skeleton", {
			"aria-hidden": true,
			...rest,
			style: merge(box, style),
		});
	}

	const bars = Array.from({ length: lines }, (_, i) =>
		view("ruvo-skeleton", {
			key: i,
			// 幅の指定がないときは、default.css が最後の行を短くする。
			style: i === lines - 1 && width !== undefined ? { ...box, width: "60%" } : box,
		}),
	);

	return view("ruvo-skeleton-lines", { "aria-hidden": true, ...rest, style, children: bars });
};

/** 数値を px の長さにする。 */
function px(value: number | string): string {
	return typeof value === "number" ? `${value}px` : value;
}

/** 決まった大きさの画像。`src` には import した画像を渡す。 */
export const Icon: Component<IconProps> = (props) => {
	const { size = 24, label, color, style, ...rest } = props;
	const box = { width: size, height: size, ...(color === undefined ? {} : { tintColor: color }) };
	// ほかの部品と同じ `aria-label` でも、読み上げる名前を指定できる。
	const name = label ?? rest["aria-label"];

	return jsx("image", {
		...rest,
		alt: name,
		"aria-hidden": name === undefined ? true : undefined,
		style: typeof style === "string"
			? `width: ${size}px; height: ${size}px; ${color === undefined ? "" : `tint-color: ${color}; `}${style}`
			: {
			...box,
			...style,
		},
	});
};

/** 小数点より後ろの桁数を返す。 */
function decimals(value: number): number {
	const [digits = "", exponent = "0"] = String(value).split("e");

	return Math.max((digits.split(".")[1]?.length ?? 0) - Number(exponent), 0);
}

/** 候補の指定を、候補の番号を選ぶ数値のスライダーに直す。一覧にない `value` は先頭にする。 */
function byIndex(props: SliderValuesProps<string | number>): SliderProps {
	const {
		values,
		value,
		lowerLimit,
		upperLimit,
		onChange,
		onValueChange,
		onSlidingStart,
		onSlidingComplete,
		...rest
	} = props;

	/** 候補の番号。一覧になければ `undefined`。 */
	const indexOf = (item: string | number | undefined): number | undefined => {
		const index = item === undefined ? -1 : values.indexOf(item);

		return index < 0 ? undefined : index;
	};

	/** 番号で呼ばれる通知を、候補の値で呼ぶ通知にする。 */
	const picked = (listener: ((value: string | number) => void) | undefined) =>
		listener && ((index: number) => {
			const item = values[index];

			if (item !== undefined) {
				listener(item);
			}
		});

	const index = indexOf(value) ?? 0;
	const text = values[index];
	const given: Record<string, unknown> = {
		"aria-valuetext": text === undefined ? undefined : String(text),
	};

	return {
		...given,
		...rest,
		min: 0,
		max: Math.max(values.length - 1, 0),
		step: 1,
		value: index,
		lowerLimit: indexOf(lowerLimit),
		upperLimit: indexOf(upperLimit),
		onChange: picked(onChange),
		onValueChange: picked(onValueChange),
		onSlidingStart: picked(onSlidingStart),
		onSlidingComplete: picked(onSlidingComplete),
	};
}

/** 指がこれより横に動いたら、値を引いているとみなす。Engine の `TOUCH_SLOP` と同じ。 */
const SLOP = 8;

/** 範囲や候補の中の値を、押す、ドラッグする、矢印キーで選ぶ。 */
function slider(props: SliderProps | SliderValuesProps<string | number>): VNode {
	const {
		value,
		minimumValue,
		maximumValue,
		min = minimumValue ?? 0,
		max = maximumValue ?? 100,
		step = 1,
		onChange,
		onValueChange,
		onSlidingStart,
		onSlidingComplete,
		lowerLimit,
		upperLimit,
		inverted,
		minimumTrackTintColor,
		maximumTrackTintColor,
		thumbTintColor,
		native,
		disabled,
		onPointerDown,
		onPointerMove,
		onPointerUp,
		onPointerCancel,
		onKeyDown,
		...rest
	} = props.values === undefined ? props : byIndex(props);
	/** ドラッグしているポインターの番号。ほかの指の操作は受けない。 */
	const [owner, setOwner] = useState<number | null>(null);

	/** ドラッグを始めた位置と、横に引き始めたか。外側の部品に指を譲るかを決める。 */
	const drag = useRef({ x: 0, y: 0, slid: false });

	const span = max > min ? max - min : 0;
	const unit = step > 0 ? step : 1;
	const digits = Math.min(Math.max(decimals(min), decimals(unit)), 100);

	/** 下限から数えた段。小数の誤差で段の少し横にある値は、その段とみなす。 */
	const steps = (distance: number): number => {
		const count = distance / unit;
		const nearest = Math.round(count);

		return Math.abs(count - nearest) < 1e-9 * Math.max(nearest, 1) ? nearest : count;
	};

	/** 範囲に収まる最後の段。HTML の range と同じく、上限が段になければ上限には届かない。 */
	const last = Math.floor(steps(span));

	/** 段の値。0.1 の 3 段目が 0.30000000000000004 にならないよう、刻みの桁に丸める。 */
	const at = (count: number): number =>
		Number((min + Math.min(Math.max(count, 0), last) * unit).toFixed(digits));

	/** 範囲に収める。数でなければ下限にする。 */
	const clamp = (next: number): number =>
		Number.isFinite(next) ? Math.min(Math.max(next, min), min + span) : min;

	const now = clamp(value);
	const percent = span > 0 ? ((now - min) / span) * 100 : 0;

	/** 操作の中で最後に選んだ値。描き直しの前に指を離しても、この値を知らせる。 */
	const latest = useRef(now);

	// 引いている途中で無効になったら、そこで操作を終える。
	useEffect(() => {
		if (disabled && owner !== null) {
			setOwner(null);
			onSlidingComplete?.(latest.current);
		}
	}, [disabled]);

	/** 利用者が選べる範囲に収め、変わったときだけ知らせる。 */
	const change = (next: number): void => {
		const clamped = clamp(
			Math.min(Math.max(next, lowerLimit ?? -Infinity), upperLimit ?? Infinity),
		);

		if (clamped !== latest.current) {
			latest.current = clamped;
			onChange?.(clamped);
			onValueChange?.(clamped);
		}
	};

	/** 押した位置に一番近い刻みを選ぶ。 */
	const pick = (event: PointerEvent): void => {
		if (event.width <= 0) {
			return;
		}

		const across = Math.min(Math.max(event.offsetX / event.width, 0), 1);
		const ratio = inverted ? 1 - across : across;

		change(at(Math.round(steps(ratio * span))));
	};

	/** ドラッグしているポインターが離れたら終える。 */
	const release = (event: PointerEvent): void => {
		if (owner === event.pointerId) {
			setOwner(null);
			onSlidingComplete?.(latest.current);
		}
	};

	/** 矢印キーと支援技術の増減を処理する。 */
	const press = (event: KeyEvent): void => {
		const here = steps(now - min);
		// 上限が段の間にあるときも、増やす操作で値を減らさない。
		const up = Math.max(at(Math.floor(here) + 1), now);
		const down = at(Math.ceil(here) - 1);
		const moves: Record<string, number> = {
			ArrowUp: up,
			ArrowRight: inverted ? down : up,
			ArrowDown: down,
			ArrowLeft: inverted ? up : down,
			Home: min,
			End: at(last),
		};
		const next = moves[event.key];

		if (next !== undefined && !disabled) {
			event.preventDefault();
			latest.current = now;
			onSlidingStart?.(now);
			change(next);
			onSlidingComplete?.(latest.current);
		}
	};

	const filled: Record<string, string> = { width: `${percent}%` };
	const thumbStyle: Record<string, string> = { left: `${inverted ? 100 - percent : percent}%` };

	if (inverted) {
		filled["align-self"] = "flex-end";
	}

	if (minimumTrackTintColor !== undefined) {
		filled["background-color"] = minimumTrackTintColor;
	}

	if (thumbTintColor !== undefined) {
		thumbStyle["background-color"] = thumbTintColor;
		thumbStyle["border-color"] = thumbTintColor;
	}

	/** OS のスライダーの操作。値は棒の中の割合で届く。 */
	const move = (event: ControlEvent): void => {
		if (event.phase === "start") {
			latest.current = now;
			onSlidingStart?.(now);
		} else if (event.phase === "end") {
			onSlidingComplete?.(latest.current);
		} else if (event.value !== undefined) {
			change(at(Math.round(steps(event.value * span))));
		}
	};

	// 選べる範囲の指定と右からの向きは OS のスライダーにないので、Ruvo が描く。
	const plain = !inverted && lowerLimit === undefined && upperLimit === undefined;
	const system = nativeControl(plain ? native : false, "slider", {
		value: percent / 100,
		disabled: disabled === true,
		tint: minimumTrackTintColor,
		track: maximumTrackTintColor,
		thumb: thumbTintColor,
	}, move);

	const fill = view("ruvo-slider-fill", { style: filled });
	const track = view("ruvo-slider-track", {
		style: maximumTrackTintColor === undefined
			? undefined
			: { "background-color": maximumTrackTintColor },
		children: fill,
	});
	const thumb = view("ruvo-slider-thumb", { style: thumbStyle });

	return view("ruvo-slider", {
		role: "slider",
		"aria-valuemin": min,
		"aria-valuemax": min + span,
		"aria-valuenow": now,
		disabled,
		// 横に引く指は、行のスワイプなどの外側の部品に取らせない。
		onStartShouldSetResponder: () => !disabled,
		// 縦に引き始めた指だけは、シートなどの外側の部品に譲る。
		onResponderTerminationRequest: (event: PointerEvent) => {
			const { x, y, slid } = drag.current;

			return !slid && Math.abs(event.y - y) > Math.abs(event.x - x);
		},
		...rest,
		...system?.props,
		style: merge(system?.size ?? {}, rest.style),
		onPointerDown: (event: PointerEvent) => {
			onPointerDown?.(event);

			if (owner !== null && owner !== event.pointerId) {
				return;
			}

			if (owner === null) {
				latest.current = now;
				drag.current = { x: event.x, y: event.y, slid: false };
				onSlidingStart?.(now);
			}

			setOwner(event.pointerId);
			pick(event);
		},
		onPointerMove: (event: PointerEvent) => {
			onPointerMove?.(event);

			if (owner === event.pointerId) {
				const { x, y } = drag.current;
				const across = Math.abs(event.x - x);

				drag.current.slid ||= across > SLOP && across >= Math.abs(event.y - y);
				pick(event);
			}
		},
		onPointerUp: (event: PointerEvent) => {
			onPointerUp?.(event);
			release(event);
		},
		onPointerCancel: (event: PointerEvent) => {
			onPointerCancel?.(event);
			release(event);
		},
		onKeyDown: (event: KeyEvent) => {
			onKeyDown?.(event);
			press(event);
		},
		children: [track, thumb],
	});
}

/** 数値の範囲か、`values` の候補から1つを選ぶ。 */
export const Slider = slider as {
	<const T extends string | number>(props: SliderValuesProps<T>): VNode;
	(props: SliderProps): VNode;
};

withParts(Checkbox, { mark: "ruvo-checkbox-mark", knob: "ruvo-checkbox-knob" }, true);
withParts(Radio, { mark: "ruvo-radio-mark", knob: "ruvo-radio-knob" }, true);
withParts(Switch, { mark: "ruvo-switch-mark", knob: "ruvo-switch-knob" }, true);
withParts(Slider, {
	track: "ruvo-slider-track",
	fill: "ruvo-slider-fill",
	thumb: "ruvo-slider-thumb",
}, true);
withParts(Progress, { bar: "ruvo-progress-bar", ring: "ruvo-ring-canvas" }, true);
withParts(Spinner, { ring: "ruvo-spinner-ring" }, true);
