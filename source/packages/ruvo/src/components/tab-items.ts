// タブの部品 (Tab、BottomTab) が共有する、項目の読み取りと選択中の内容の表示。
import { useViewport } from "ruvo/app";
import { message } from "ruvo/messages";
import { Fragment, jsx } from "ruvo/jsx-runtime";
import type { Child, Component, VNode } from "ruvo/jsx-runtime";
import { host } from "ruvo/operation";
import { screenClassName, screenPreset } from "ruvo/routes";
import type { ScreenAnimation, TabRouter } from "ruvo/routes";
import { useLayoutEffect, useRef, useState } from "ruvo/state";
import { useMotionEnd } from "ruvo/timer";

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
	/** `selectedIcon` の別名。下タブではガラスが重なる間にも使う。 */
	activeIcon?: TabIcon;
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

		// 別名を使った場合も、直接指定より options を優先する。
		const selectedIcon = options?.selectedIcon ?? options?.activeIcon
			?? merged.selectedIcon ?? merged.activeIcon;

		entries.push({ ...merged, selectedIcon, name: id, component, content });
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

/** 上下のタブバーで開始パスを共有する。子の Router が起動時のリンクを読む前に登録する。 */
export function useRouterTabs(target: TabRouter | undefined, paths: readonly string[]): void {
	const [registered] = useState<string[]>(() => []);

	registered.splice(0, registered.length, ...paths);

	const forget = target?.declare(registered);

	useLayoutEffect(() => forget, [target]);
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
 *
 * 直前の内容には、動きが終わるまで `ruvo-tab-leaving` を付ける。default.css では隠すので、
 * アプリの CSS が表示と動きを指定したときだけ退場が見える。
 * 動きの終わりを通知できないホストと、動きを減らす設定では付けない。
 */
export function useTabPanes(
	entries: readonly TabEntry[], selected: string, motion: TabAnimationProps = {},
): Child {
	const [visited] = useState<Set<string>>(() => new Set());
	const shown = useRef({
		name: selected, switched: false, forward: true, from: null as string | null, serial: 0,
	});
	const before = shown.current;
	const [ended, setEnded] = useState(0);
	const { reducedMotion } = useViewport();
	const exits = !reducedMotion && host()?.hostInfo?.motionEnd === true;

	if (before.name !== selected) {
		const index = (name: string): number => entries.findIndex((entry) => entry.name === name);

		shown.current = {
			name: selected, switched: true, forward: index(selected) > index(before.name),
			from: exits ? before.name : null, serial: before.serial + 1,
		};
	}

	const { from, serial } = shown.current;
	const gone = exits && serial > ended ? from : null;
	// 番号を待つ単位にして、続けて切り替えたときの古い終了通知を無視する。
	const exit = useMotionEnd(gone === null ? null : serial, 0, () => setEnded(serial));

	visited.add(selected);

	return entries.filter((entry) => visited.has(entry.name)).map((entry) => {
		const current = entry.name === selected;
		const leaving = !current && entry.name === gone;
		const { name, style, keyframes } = current && shown.current.switched
			? paneMotion({
				animation: entry.animation ?? motion.animation,
				animationDuration: entry.animationDuration ?? motion.animationDuration,
			}, shown.current.forward)
			: { name: "", keyframes: undefined, style: {} };
		let classes = name ? `ruvo-tab-pane ${name}` : "ruvo-tab-pane";

		if (leaving) {
			classes = "ruvo-tab-pane ruvo-tab-leaving";
		}

		return jsx("view", {
			ruvoKeyframes: keyframes,
			...(leaving && exit),
			class: classes,
			role: "tabpanel",
			style: current ? style : leaving ? {} : { display: "none" },
			// 退場中の内容は、操作も読み上げも受けない。
			pointerEvents: leaving ? "none" : undefined,
			"aria-hidden": leaving ? true : undefined,
			children: entry.component ? jsx(entry.component, {}) : entry.content,
		}, entry.name);
	});
}
