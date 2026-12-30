// 色を選ぶ部品。丸い色見本を押すと、OS の色の部品か、Ruvo の面を開く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { fromHsl, hexColor, toHsl } from "ruvo/color-value";
import type { Hsl } from "ruvo/color-value";
import { Slider } from "ruvo/controls";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { hasDialog, openDialog } from "ruvo/native-dialog";
import { Popover } from "ruvo/popover";
import { styleText } from "ruvo/props";
import { useEffect, useRef, useState } from "ruvo/state";
import { clock } from "ruvo/timer";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;

export type ColorPickerProps = ViewProps & NativeChoice & {
	/** `#rrggbb` か `#rrggbbaa`。 */
	value: string;
	/** `alpha` なら `#rrggbbaa`、ほかは `#rrggbb` を受け取る。 */
	onChange?: (value: string) => void;
	/** 透明度も選ぶ。 */
	alpha?: boolean;
	disabled?: boolean;
} & Parts<"well" | "panel" | "swatches" | "swatch" | "slider" | "track" | "hex" | "popover">;

/** 見本に並べる色。 */
const SWATCHES = [
	"#ff3b30", "#ff9500", "#ffcc00", "#34c759", "#00c7be", "#007aff",
	"#5856d6", "#af52de", "#ff2d55", "#a2845e", "#ffffff", "#000000",
];

/** 色相の帯の色。 */
const RAINBOW = "#ff0000, #ffff00, #00ff00, #00ffff, #0000ff, #ff00ff, #ff0000";

type PanelProps = {
	color: string;
	alpha: boolean;
	pick: (color: string) => void;
};

/** 色相、彩度、明度、透明度のスライダーと、見本と、# の入力欄。 */
const Panel: Component<PanelProps> = ({ color, alpha, pick }) => {
	// 白や黒では色相が色の文字に残らないので、スライダーの位置は別に持つ。
	const [hsl, setHsl] = useState<Hsl>(() => toHsl(color));
	const [draft, setDraft] = useState<string | null>(null);
	const made = useRef(color);

	useEffect(() => {
		if (color !== made.current) {
			made.current = color;
			setHsl(toHsl(color));
		}
	}, [color]);

	const latest = useRef(color);

	latest.current = color;

	/** アプリが値を変えなかったら、スライダーを今の色の位置へ戻す。 */
	const resync = (): void => {
		// 知らせた値が `color` に届くのを待ってから比べる。
		clock.setTimeout(() => {
			if (latest.current !== made.current) {
				made.current = latest.current;
				setHsl(toHsl(latest.current));
			}
		}, 0);
	};
	const use = (next: string): void => {
		made.current = next;
		pick(next);
	};
	const hue = `hsl(${hsl.hue}, ${hsl.saturation}%, 50%)`;
	const bar = (
		name: "hue" | "saturation" | "lightness" | "opacity",
		key: keyof Hsl,
		max: number,
		gradient: string,
	): VNode => jsx(Slider, {
		class: "ruvo-color-slider",
		native: false,
		"aria-label": builtinLabel(name),
		min: 0,
		max,
		value: hsl[key],
		style: { "--ruvo-color-track": `linear-gradient(to right, ${gradient})` },
		onChange: (value: number) => {
			const next = { ...hsl, [key]: value };

			setHsl(next);
			setDraft(null);
			use(fromHsl(next));
		},
		onSlidingComplete: resync,
	}, name);
	const middle = `hsl(${hsl.hue}, ${hsl.saturation}%, 50%)`;
	const gray = `hsl(${hsl.hue}, 0%, ${hsl.lightness}%)`;
	const full = `hsl(${hsl.hue}, 100%, ${hsl.lightness}%)`;

	return jsx("view", {
		class: "ruvo-color-panel",
		children: [
			bar("hue", "hue", 360, RAINBOW),
			bar("saturation", "saturation", 100, `${gray}, ${full}`),
			bar("lightness", "lightness", 100, `#000000, ${middle}, #ffffff`),
			alpha ? bar("opacity", "alpha", 100, `rgba(128, 128, 128, 0), ${hue}`) : null,
			jsx("view", {
				class: "ruvo-color-swatches",
				children: SWATCHES.map((swatch) => jsx("button", {
					class: color.startsWith(swatch)
						? "ruvo-color-swatch ruvo-checked" : "ruvo-color-swatch",
					style: { "background-color": swatch },
					"aria-label": swatch,
					"aria-pressed": color.startsWith(swatch),
					onPress: () => {
						const next = `${swatch}${color.slice(7)}`;

						setHsl(toHsl(next));
						setDraft(null);
						use(next);
						resync();
					},
				}, swatch)),
			}),
			jsx("input", {
				class: "ruvo-color-hex",
				"aria-label": "#",
				value: draft ?? color.slice(0, alpha ? 9 : 7),
				maxLength: 9,
				onChangeText: (text: string) => {
					setDraft(text);

					const next = hexColor(text);

					if (next) {
						setHsl(toHsl(next));
						use(next);
					}
				},
				onEndEditing: () => {
					setDraft(null);
					resync();
				},
			}),
		],
	});
};

/** 色を選ぶ。 */
export const ColorPicker: Component<ColorPickerProps> = (props) => {
	const {
		value, onChange, alpha = false, disabled, native, class: given, className, style, ...rest
	} = props;
	const color = hexColor(value) ?? "#000000ff";
	const [open, setOpen] = useState(false);
	const latest = useRef({ alpha, onChange, color });
	/** 開いている OS の表示を閉じる関数。 */
	const shut = useRef<(() => void) | null>(null);

	latest.current = { alpha, onChange, color };
	useEffect(() => () => shut.current?.(), []);
	// 無効になったら閉じる。もう一度使えるようになっても、勝手に開かない。
	useEffect(() => {
		if (disabled) {
			setOpen(false);
			shut.current?.();
			shut.current = null;
		}
	}, [disabled]);

	/** 透明度を選ばないときは、落として知らせる。 */
	const pick = (next: string): void => {
		const full = hexColor(next);

		if (!full) {
			return;
		}

		const shape = latest.current;
		const text = shape.alpha ? full : full.slice(0, 7);

		if (text !== (shape.alpha ? shape.color : shape.color.slice(0, 7))) {
			shape.onChange?.(text);
		}
	};
	const spec = { text: color, disabled: disabled === true };
	const received = (event: { text?: string }) => {
		if (event.text !== undefined) {
			pick(event.text);
		}
	};
	// 透明度を選ばないときは、選べない見せ方があれば使う。選ぶときは対応する部品だけを使う。
	const system = alpha
		? nativeControl(native, "color", { ...spec, alpha: true }, received)
		: nativeControl(native, "color", { ...spec, variant: "opaque" }, received)
			?? nativeControl(native, "color", spec, received);

	const press = (): void => {
		if (native === false || !hasDialog("color")) {
			setOpen(true);
			return;
		}

		if (shut.current) {
			return;
		}

		shut.current = openDialog({
			kind: "color",
			title: props["aria-label"],
			buttons: [
				{ label: builtinLabel("cancel"), role: "cancel" }, { label: builtinLabel("done") },
			],
			cancelable: true,
			input: { value: color },
		}, ({ button, text }) => {
			shut.current = null;

			if (button === 1) {
				pick(text);
			}
		});
	};

	const well = jsx("button", {
		...system?.props,
		class: system ? "ruvo-color-well ruvo-native-size" : "ruvo-color-well",
		style: [
			styleText({ "background-color": alpha ? color : color.slice(0, 7) }),
			system && styleText(system.size),
		].filter(Boolean).join("; "),
		"aria-label": props["aria-label"] ?? builtinLabel("color"),
		"aria-valuetext": color.slice(0, alpha ? 9 : 7),
		"aria-expanded": open,
		disabled,
		onPress: press,
	});

	return jsx(Popover, {
		ruvoInherit: true,
		...rest,
		"aria-label": undefined,
		class: ["ruvo-color", className ?? given].filter(Boolean).join(" "),
		style,
		visible: open && !disabled,
		onClose: () => setOpen(false),
		panelClass: "ruvo-picker-panel",
		content: open ? jsx(Panel, { color, alpha, pick }) : null,
		children: well,
	});
};

withParts(ColorPicker, {
	well: "ruvo-color-well",
	panel: "ruvo-color-panel",
	swatches: "ruvo-color-swatches",
	swatch: "ruvo-color-swatch",
	slider: "ruvo-color-slider",
	track: "ruvo-color-track",
	hex: "ruvo-color-hex",
	popover: "ruvo-popover",
}, true);
