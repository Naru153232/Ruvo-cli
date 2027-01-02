// 小さな表示の部品。人の印、件数、札、枠、開閉する見出し、浮かぶボタン、検索欄。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, VNode, ClickEvent, Component, ElementHandle, ElementProps,
} from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { nativeControl } from "ruvo/native-control";
import { styleText } from "ruvo/props";
import { useRef, useState } from "ruvo/state";
import { useExit, useExitContent } from "ruvo/timer";

type ViewProps = ElementProps["view"];

export type AvatarProps = ViewProps & {
	/** 画像の場所。省略するか読めないときは、名前の頭文字を出す。 */
	src?: string;
	/** 人の名前。読み上げにも使う。 */
	name: string;
	/** 一辺の長さ(px)。省略すると 40。 */
	size?: number;
	/** 頭文字の後ろの色。省略すると、名前ごとに決まった色。 */
	color?: string;
} & Parts<"image" | "text">;

export type BadgeProps = ViewProps & {
	/** 出す件数か文字。省略すると、点だけを出す。0 は出さない。 */
	value?: number | string;
	/** これより大きい件数は `99+` のように出す。省略すると 99。 */
	max?: number;
	color?: string;
	/** 印を付ける要素。省略すると、印だけを出す。 */
	children?: Child;
} & Parts<"badge" | "text">;

export type ChipProps = ViewProps & {
	label: string;
	selected?: boolean;
	/** 文字の前に出す絵柄。 */
	icon?: Child;
	/** 指定すると、取り除くボタンを出す。 */
	onRemove?: () => void;
} & Parts<"label" | "remove">;

export type AccordionProps = Omit<ViewProps, "title"> & {
	/** 見出し。押すと開閉する。 */
	title: Child;
	/** 開閉の状態。省略すると部品が持つ。 */
	open?: boolean;
	/** 部品が状態を持つときの、最初の状態。 */
	defaultOpen?: boolean;
	onChange?: (open: boolean) => void;
} & Parts<"header" | "title" | "mark" | "body">;

export type FloatingButtonProps = ElementProps["button"] & {
	/** 絵柄。 */
	icon?: Child;
	/** 絵柄の横に出す文字。省略するときは `aria-label` を指定する。 */
	label?: string;
	/** 画面の角。省略すると右下。 */
	position?: "bottom-right" | "bottom-left" | "bottom-center";
	color?: string;
} & Parts<"label">;

export type SearchBarProps = Omit<ElementProps["input"], "type" | "value" | "onChange"> & {
	value: string;
	onChange?: (value: string) => void;
	/** キーボードの検索キーを押したときに呼ぶ。 */
	onSearch?: (value: string) => void;
	/** 指定すると、やめるボタンを出す。 */
	onCancel?: () => void;
	/** `true` のときだけ、OS の検索欄があればそれを使う。 */
	native?: boolean;
} & Parts<"box" | "lens" | "input" | "clear" | "cancel">;

/** 既定のクラスをアプリのクラスの前に付ける。 */
function names(own: string, props: { class?: string; className?: string }): string {
	return [own, props.className ?? props.class].filter(Boolean).join(" ");
}

/** 部品の宣言の後ろに、アプリの `style` を足す。 */
function merge(own: Record<string, string>, style: ViewProps["style"]): string | undefined {
	return [styleText(own), styleText(style)].filter(Boolean).join("; ") || undefined;
}

/** 姓と名の頭文字を、2文字まで取り出す。空白のない名前は1文字にする。 */
export function initials(name: string): string {
	const words = name.trim().split(/\s+/).filter(Boolean);
	const picked = words.length > 1 ? [words[0]!, words[words.length - 1]!] : words;

	return picked.map((word) => [...word][0]!.toUpperCase()).join("");
}

/** 名前から、いつも同じ色相を選ぶ。 */
function hue(name: string): number {
	let sum = 0;

	for (const character of name) {
		sum = (sum * 31 + character.codePointAt(0)!) % 360;
	}

	return sum;
}

/** 人や団体を、丸い画像か頭文字で示す。 */
export const Avatar: Component<AvatarProps> = (props) => {
	const { src, name, size, color, class: given, className, style, ...rest } = props;
	const [failed, setFailed] = useState<string | null>(null);
	// 指定がない大きさと色は default.css が決め、アプリの CSS で変えられる。
	const box: Record<string, string> = size === undefined ? {} : {
		width: `${size}px`,
		height: `${size}px`,
		"font-size": `${Math.round(size * 0.4)}px`,
	};

	if (color === undefined) {
		box["--ruvo-avatar-color"] = `hsl(${hue(name)}, 55%, 42%)`;
	} else {
		box["background-color"] = color;
	}

	return jsx("view", {
		role: "img",
		"aria-label": name,
		...rest,
		class: names("ruvo-avatar", { class: given, className }),
		style: merge(box, style),
		children: src !== undefined && failed !== src
			? jsx("image", {
				class: "ruvo-avatar-image", src, alt: "", onError: () => setFailed(src),
			})
			: jsx("text", { class: "ruvo-avatar-text", children: initials(name) }),
	});
};

/** 要素の右上か、文字の横に、件数や点を出す。 */
export const Badge: Component<BadgeProps> = (props) => {
	const {
		value, max = 99, color, children, class: given, className, style, ...rest
	} = props;
	const text = typeof value === "number" && value > max ? `${max}+` : value;
	const mark = value === 0
		? null
		: jsx("view", {
			class: text === undefined ? "ruvo-badge ruvo-badge-dot" : "ruvo-badge",
			style: color === undefined ? undefined : { "background-color": color },
			children: text === undefined
				? null
				: jsx("text", { class: "ruvo-badge-text", children: String(text) }),
		});
	const hasTarget = children !== undefined && children !== null;

	return jsx("view", {
		...rest,
		class: names(hasTarget ? "ruvo-badge-anchor" : "ruvo-badge-inline", {
			class: given, className,
		}),
		style,
		children: [children, mark],
	});
};

// 文字の「×」はフォントで上下の位置がずれるので、線で描いて中央に置く。
const CROSS = JSON.stringify([
	{ type: "line", x1: 1, y1: 1, x2: 7, y2: 7, stroke: "currentColor", lineWidth: 1.6 },
	{ type: "line", x1: 7, y1: 1, x2: 1, y2: 7, stroke: "currentColor", lineWidth: 1.6 },
]);

/** 消すボタンの中の×。 */
function cross(): VNode {
	return jsx("canvas", { style: { width: "8px", height: "8px" }, commands: CROSS });
}

/** 絞り込みの条件や選んだものを示す、小さな札。 */
export const Chip: Component<ChipProps> = (props) => {
	const {
		label, selected, icon, onRemove, onPress, onClick, disabled, class: given, className,
		...rest
	} = props;
	const press = onPress ?? onClick;
	const own = selected ? "ruvo-chip ruvo-checked" : "ruvo-chip";

	return jsx("view", {
		role: press ? "button" : undefined,
		"aria-pressed": press && selected !== undefined ? selected : undefined,
		disabled,
		...rest,
		class: names(own, { class: given, className }),
		onPress: press,
		children: [
			icon ?? null,
			jsx("text", { class: "ruvo-chip-label", children: label }),
			onRemove
				? jsx("button", {
					class: "ruvo-chip-remove",
					"aria-label": builtinLabel("remove"),
					disabled,
					onPress: (event: ClickEvent) => {
						event.stopPropagation();
						onRemove();
					},
					children: cross(),
				})
				: null,
		],
	});
};

/** 角の丸い、影の付いた枠。 */
export const Card: Component<ViewProps> = (props) =>
	jsx("view", { ...props, class: names("ruvo-card", props), className: undefined });

/** 閉じる動きの長さ(ミリ秒)。default.css の `ruvo-leaving` と合わせる。 */
const CLOSING = 150;

/** 見出しを押すと、中身を開閉する。 */
export const Accordion: Component<AccordionProps> = (props) => {
	const {
		title, open: given, defaultOpen = false, onChange, children, disabled, class: name,
		className, ...rest
	} = props;
	const [own, setOwn] = useState(defaultOpen);
	const open = given ?? own;
	const [shown, exit] = useExit(open, CLOSING);
	const content = useExitContent(open, shown, children);

	return jsx("view", {
		...rest,
		class: names("ruvo-accordion", { class: name, className }),
		children: [
			jsx("view", {
				class: "ruvo-accordion-header",
				role: "button",
				"aria-expanded": open,
				disabled,
				onPress: () => {
					setOwn(!open);
					onChange?.(!open);
				},
				children: [
					jsx("view", {
						class: "ruvo-accordion-title",
						children: typeof title === "string" ? jsx("text", { children: title }) : title,
					}),
					jsx("view", {
						class: open ? "ruvo-accordion-mark ruvo-checked" : "ruvo-accordion-mark",
						"aria-hidden": true,
					}),
				],
			}),
			shown
				? jsx("view", {
					class: open ? "ruvo-accordion-body" : "ruvo-accordion-body ruvo-leaving",
					"aria-hidden": open ? undefined : true,
					pointerEvents: open ? undefined : "none",
					...exit,
					children: content,
				})
				: null,
		],
	});
};

/** 画面の角に浮かべる、いちばん大事な操作のボタン。 */
export const FloatingButton: Component<FloatingButtonProps> = (props) => {
	const {
		icon, label, position = "bottom-right", color, class: given, className, style, children,
		...rest
	} = props;

	return jsx("button", {
		...rest,
		class: names(`ruvo-fab ruvo-fab-${position}`, { class: given, className }),
		style: merge(color === undefined ? {} : { "background-color": color }, style),
		children: [
			icon ?? null,
			label === undefined ? null : jsx("text", { class: "ruvo-fab-label", children: label }),
			children,
		],
	});
};

/** 虫眼鏡の絵柄。文字と同じ色で描く。 */
const LENS = JSON.stringify([
	{ type: "circle", x: 7, y: 7, radius: 5, stroke: "currentColor", lineWidth: 1.6 },
	{ type: "line", x1: 11, y1: 11, x2: 15, y2: 15, stroke: "currentColor", lineWidth: 1.6 },
]);

/** 虫眼鏡、消すボタン、やめるボタンの付いた検索欄。 */
export const SearchBar: Component<SearchBarProps> = (props) => {
	const {
		value, onChange, onSearch, onCancel, class: given, className, style, disabled, native,
		ref, ...rest
	} = props;
	const input = useRef<ElementHandle | null>(null);
	// OS の欄で決定したときに、直前の文字の通知を含めた値を使う。
	const latest = useRef(value);

	latest.current = value;

	const system = nativeControl(native === true, "search", {
		text: value,
		placeholder: rest.placeholder,
		disabled: disabled === true,
	}, (event) => {
		if (event.phase === "end") {
			onSearch?.(latest.current);
		} else if (event.text !== undefined) {
			latest.current = event.text;
			onChange?.(event.text);
		}
	});

	return jsx("view", {
		role: "search",
		class: names("ruvo-search", { class: given, className }),
		style,
		children: [
			jsx("view", {
				...system?.props,
				class: system ? "ruvo-search-box ruvo-native-size" : "ruvo-search-box",
				style: system ? styleText(system.size) : undefined,
				children: [
					jsx("canvas", {
						class: "ruvo-search-lens",
						style: { width: "16px", height: "16px" },
						commands: LENS,
					}),
					jsx("input", {
						enterKeyHint: "search",
						...rest,
						// アプリの `ref` にも、同じ要素を渡す。
						ref: (element: ElementHandle | null) => {
							input.current = element;

							if (typeof ref === "function") {
								ref(element);
							} else if (ref) {
								ref.current = element;
							}
						},
						class: "ruvo-search-input",
						type: "text",
						disabled,
						value,
						onChangeText: onChange,
						onSubmitEditing: () => onSearch?.(value),
					}),
					value !== "" && !disabled
						? jsx("button", {
							class: "ruvo-chip-remove",
							"aria-label": builtinLabel("clear"),
							onPress: () => {
								onChange?.("");
								// OS の検索欄と同じく、続けて入力できるようにする。
								input.current?.focus();
							},
							children: cross(),
						})
						: null,
				],
			}),
			onCancel
				? jsx("button", {
					class: "ruvo-search-cancel",
					disabled,
					onPress: () => {
						onChange?.("");
						onCancel();
					},
					children: builtinLabel("cancel"),
				})
				: null,
		],
	});
};

withParts(Avatar, { image: "ruvo-avatar-image", text: "ruvo-avatar-text" });
withParts(Badge, { badge: "ruvo-badge", text: "ruvo-badge-text" });
withParts(Chip, { label: "ruvo-chip-label", remove: "ruvo-chip-remove" });
withParts(Accordion, {
	header: "ruvo-accordion-header",
	title: "ruvo-accordion-title",
	mark: "ruvo-accordion-mark",
	body: "ruvo-accordion-body",
});
withParts(FloatingButton, { label: "ruvo-fab-label" });
withParts(SearchBar, {
	box: "ruvo-search-box",
	lens: "ruvo-search-lens",
	input: "ruvo-search-input",
	clear: "ruvo-chip-remove",
	cancel: "ruvo-search-cancel",
}, true);
