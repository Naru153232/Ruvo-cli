// 星の数で評価を示し、選ぶ部品。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type {
	ClickEvent, Component, ElementProps, KeyEvent, PointerEvent, VNode,
} from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { styleText } from "ruvo/props";
import { useRef } from "ruvo/state";

type ViewProps = Omit<ElementProps["view"], "children" | "onChange">;

export type RatingProps = ViewProps & NativeChoice & {
	/** 星の数。 */
	value: number;
	/** 星の総数。省略すると 5。 */
	max?: number;
	/** 省略すると、表示だけになる。 */
	onChange?: (value: number) => void;
	/** 半分の星を表示し、選べるようにする。指定すると Ruvo が描く。 */
	allowHalf?: boolean;
	/** 塗る色。 */
	color?: string;
	disabled?: boolean;
} & Parts<"star">;

/** 24px の星の頂点。上から時計回りに、外側と内側を交互に並べる。 */
const POINTS = Array.from({ length: 10 }, (_, index) => {
	const angle = (index * Math.PI) / 5;
	const radius = index % 2 === 0 ? 11 : 4.8;

	return [12 + radius * Math.sin(angle), 12.8 - radius * Math.cos(angle)] as const;
});

/** 頂点を閉じた道順にする。 */
function path(points: readonly (readonly [number, number])[]): string {
	return `M${points.map(([x, y]) => `${x.toFixed(2)} ${y.toFixed(2)}`).join("L")}Z`;
}

const WHOLE = path(POINTS);
// 真上と真下の頂点を結んだ左半分。
const HALF = path([POINTS[0]!, ...POINTS.slice(5)]);

/** 1つの星。`fill` は 0、0.5、1。 */
function star(fill: number, color: string): string {
	return JSON.stringify([
		{ type: "path", d: WHOLE, stroke: color, lineWidth: 1.5, join: "round", fill: "transparent" },
		...(fill > 0 ? [{ type: "path", d: fill >= 1 ? WHOLE : HALF, fill: color }] : []),
	]);
}

/** 星で評価する。 */
export const Rating: Component<RatingProps> = (props) => {
	const {
		value, max = 5, onChange, allowHalf, color, disabled, native, class: given, className,
		style, onKeyDown, ...rest
	} = props;
	const count = Math.max(Math.floor(max) || 0, 1);
	const unit = allowHalf ? 0.5 : 1;
	const now = Math.min(Math.max(Math.round((value || 0) / unit) * unit, 0), count);
	const editable = onChange !== undefined;
	/** 押した位置が星の左半分だったか。 */
	const half = useRef(false);
	const choose = (next: number): void => {
		const clamped = Math.min(Math.max(next, 0), count);

		if (clamped !== now && !disabled) {
			onChange?.(clamped);
		}
	};
	const system = nativeControl(editable && !allowHalf ? native : false, "rating", {
		value: now,
		items: Array.from({ length: count }, () => ""),
		disabled: disabled === true,
		tint: color,
	}, (event) => {
		if (event.value !== undefined) {
			choose(Math.round(event.value));
		}
	});

	const stars = Array.from({ length: count }, (_, at): VNode => jsx("view", {
		class: "ruvo-rating-star",
		tabIndex: editable ? -1 : undefined,
		onPointerDown: editable ? (event: PointerEvent) => {
			half.current = allowHalf === true && event.offsetX < event.width / 2;
		} : undefined,
		onPress: editable ? (event: ClickEvent) => {
			event.stopPropagation();
			choose(at + (half.current ? 0.5 : 1));
			half.current = false;
		} : undefined,
		children: jsx("canvas", {
			class: "ruvo-rating-canvas",
			commands: star(now >= at + 1 ? 1 : now > at ? 0.5 : 0, color ?? "currentColor"),
		}),
	}, at));

	/** 矢印で1段、Home と End で端へ移る。 */
	const press = (event: KeyEvent): void => {
		onKeyDown?.(event);

		const moves: Record<string, number> = {
			ArrowLeft: now - unit,
			ArrowDown: now - unit,
			ArrowRight: now + unit,
			ArrowUp: now + unit,
			Home: 0,
			End: count,
		};
		const next = moves[event.key];

		if (next !== undefined && editable) {
			event.preventDefault();
			choose(next);
		}
	};

	return jsx("view", {
		role: editable ? "slider" : "img",
		"aria-label": editable ? builtinLabel("rating") : `${builtinLabel("rating")} ${now} / ${count}`,
		...(editable ? {
			"aria-valuemin": 0,
			"aria-valuemax": count,
			"aria-valuenow": now,
			tabIndex: disabled ? -1 : 0,
			onKeyDown: press,
		} : {}),
		disabled,
		...rest,
		...system?.props,
		class: [
			"ruvo-rating", system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		children: stars,
	});
};

withParts(Rating, { star: "ruvo-rating-star" }, true);
