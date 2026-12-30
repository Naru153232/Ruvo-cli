// タブの部品 (Tab、BottomTab) が共有する、項目の読み取りと選択中の内容の表示。
import { message } from "ruvo/messages";
import { Fragment, jsx } from "ruvo/jsx-runtime";
import type { Child, Component, VNode } from "ruvo/jsx-runtime";
import { screenClassName, screenPreset } from "ruvo/routes";
import type { ScreenAnimation } from "ruvo/routes";
import { useRef, useState } from "ruvo/state";

/**
 * タブを切り替えた時の、内容の出し方。`shift` は選んだ側から少し寄りながら現れる。
 * ほかの名前は `Screen` の `animation` と同じ。
 */
export type TabAnimation = ScreenAnimation | "shift";

export type TabAnimationProps = {
	/** 切り替えた内容の出し方。省略すると `none` で、すぐに切り替える。 */
	animation?: TabAnimation;
	/** 出すのにかける時間(ミリ秒)。 */
	animationDuration?: number;
};

/** アイコン。`import` した画像、`<Icon />` のような部品、選択の状態から作る関数のいずれか。 */
export type TabIcon = Child | ((state: { selected: boolean }) => Child);

export type TabItemOptions = {
	/** 見出し。 */
	title?: string;
	icon?: TabIcon;
	/** 選んでいる間のアイコン。省略すると `icon` を使う。 */
	selectedIcon?: TabIcon;
	/** 0 と空文字は表示しない。`true` は数字のない点。 */
	badge?: number | string | boolean;
	/** `search` は検索のタブ。iOS 18 以降は OS の検索タブになる。 */
	role?: "search";
	/** 横のバー (`layout`) で、項目をまとめる見出し。 */
	section?: string;
	/** バーに出さない。内容は `value` などで開ける。 */
	hidden?: boolean;
	/** 押せなくする。 */
	disabled?: boolean;
	/** SF Symbols の名前。`NativeBottomTab` の iOS のタブだけが使う。 */
	systemIcon?: string;
	/** 選んでいる間の SF Symbols の名前。 */
	selectedSystemIcon?: string;
} & TabAnimationProps;

export type TabItemProps = TabItemOptions & {
	/** 項目を区別する値。省略すると `title`。 */
	name?: string;
	/** 属性をまとめて指定する。同じ名前の属性より優先する。 */
	options?: TabItemOptions;
	/** 選んだときに表示する部品。 */
	component?: Component<Record<string, never>>;
	/** `component` の代わりに、表示する内容を直接書く。 */
	children?: Child;
};

export type TabEntry = TabItemOptions & {
	name: string;
	component?: Component<Record<string, never>>;
	content?: Child;
};

export type TabSelectionProps = {
	/** 選んでいる項目の `name`。指定すると自分で切り替える。 */
	value?: string;
	/** 最初に選ぶ項目の `name`。省略すると最初の項目。 */
	defaultValue?: string;
	onChange?: (value: string) => void;
};

/** 100 以上は省略して表示する。点の指定 (`true`) は空白にする。 */
export function badgeText(badge: number | string | boolean | undefined): string {
	if (typeof badge === "boolean") {
		return badge ? " " : "";
	}

	if (typeof badge === "number") {
		return badge > 99 ? "99+" : badge > 0 ? String(badge) : "";
	}

	return badge ?? "";
}

/** 文字列は画像として、ほかは部品としてアイコンを作る。 */
export function iconView(icon: TabIcon, selected: boolean, name: string): Child {
	const source = typeof icon === "function" ? icon({ selected }) : icon;

	if (!source) {
		return null;
	}

	if (typeof source === "string") {
		return jsx("image", { class: name, src: source, "aria-hidden": true });
	}

	return jsx("view", { class: name, "aria-hidden": true, children: source });
}

/** 子を、項目とそのほかに分ける。 */
export function collectTabs(children: Child, item: Component<TabItemProps>): { entries: TabEntry[]; rest: Child[] } {
	const entries: TabEntry[] = [];
	const rest: Child[] = [];
	const visit = (child: Child): void => {
		if (Array.isArray(child)) {
			child.forEach(visit);
			return;
		}

		if (child === null || child === undefined || typeof child === "boolean") {
			return;
		}

		const node = typeof child === "object" ? (child as VNode) : undefined;

		if (node?.type === Fragment) {
			visit(node.props.children as Child);
			return;
		}

		if (node?.type !== item) {
			rest.push(child);
			return;
		}

		const { options, name, component, children: content, ...given } = node.props as TabItemProps;
		const merged = { ...given, ...options };
		const id = name ?? merged.title;

		if (id === undefined) {
			throw new Error(message("tabs.name"));
		}

		entries.push({ ...merged, name: id, component, content });
	};

	visit(children);

	return { entries, rest };
}

/** 選んでいる項目の `name` と、切り替える処理を作る。 */
export function useTabSelection(
	entries: readonly TabEntry[], props: TabSelectionProps,
): { selected: string; select: (next: string) => void } {
	const [inner, setInner] = useState<string | undefined>(() => props.defaultValue);
	const wanted = props.value ?? inner;
	const selected = entries.some((entry) => entry.name === wanted) ? wanted! : (entries[0]?.name ?? "");
	const select = (next: string): void => {
		setInner(next);

		if (next !== selected) {
			props.onChange?.(next);
		}
	};

	return { selected, select };
}

/** 内容を出す動きの、クラスと `style`。`forward` は後ろの項目を選んだとき。 */
function paneMotion(motion: TabAnimationProps, forward: boolean) {
	const { animation = "none", animationDuration: duration } = motion;

	if (animation === "none") {
		return { name: "", keyframes: undefined, style: {} };
	}

	let name = "";
	let custom: string | undefined;

	if (typeof animation !== "string") {
		// TS で作った動きは、現れる動きだけを使う。
		const time = duration ?? animation.duration ?? 300;

		return {
			name: "",
			keyframes: animation.css,
			style: { animation: `${animation.name}-enter ${time}ms ${animation.easing} backwards` },
		};
	}

	if (animation === "shift") {
		name = forward ? "ruvo-tab-shift-next" : "ruvo-tab-shift-previous";
	} else if (animation === "default") {
		name = "ruvo-screen-fade";
	} else if (screenPreset(animation)) {
		name = `ruvo-screen-${screenPreset(animation)}`;
	} else if (screenClassName(animation)) {
		name = `ruvo-screen-${animation}`;
	} else {
		custom = animation;
	}

	return {
		name,
		keyframes: undefined,
		style: {
			animation: custom,
			animationDuration: duration === undefined ? undefined : `${duration}ms`,
		},
	};
}

/**
 * 項目の内容。開いたことのある内容は隠して残し、状態を保つ。
 * 切り替えるまでは動かさないので、最初の内容はそのまま表示する。
 */
export function useTabPanes(
	entries: readonly TabEntry[], selected: string, motion: TabAnimationProps = {},
): Child {
	const [visited] = useState<Set<string>>(() => new Set());
	const shown = useRef({ name: selected, switched: false, forward: true });
	const before = shown.current;

	if (before.name !== selected) {
		const index = (name: string): number => entries.findIndex((entry) => entry.name === name);

		shown.current = {
			name: selected, switched: true, forward: index(selected) > index(before.name),
		};
	}

	visited.add(selected);

	return entries.filter((entry) => visited.has(entry.name)).map((entry) => {
		const current = entry.name === selected;
		const { name, style, keyframes } = current && shown.current.switched
			? paneMotion({
				animation: entry.animation ?? motion.animation,
				animationDuration: entry.animationDuration ?? motion.animationDuration,
			}, shown.current.forward)
			: { name: "", keyframes: undefined, style: {} };

		return jsx("view", {
			ruvoKeyframes: keyframes,
			class: name ? `ruvo-tab-pane ${name}` : "ruvo-tab-pane",
			role: "tabpanel",
			style: current ? style : { display: "none" },
			children: entry.component ? jsx(entry.component, {}) : entry.content,
		}, entry.name);
	});
}
