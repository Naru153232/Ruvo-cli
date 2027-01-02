/// <reference path="./env.d.ts" />
import type {} from "ruvo/clock";
// `ruvo/jsx-runtime`: JSX が呼ぶ関数と型。実行時の import を持たず、特定の JS エンジンに依存しない。
import { message } from "ruvo/messages";


export type Key = string | number;
export type Child = VNode | string | number | boolean | null | undefined | Child[];
export type Component<P = any> = (props: P) => Child;

export type VNode = {
	type: string | Component;
	props: Record<string, any>;
	key: Key | null;
};

/** `<>…</>` の型が通るようコンポーネント型にしているが、実体は目印。 */
export const Fragment: Component<{ children?: Child }> = Symbol.for("ruvo.fragment") as never;

export type ErrorBoundaryProps = {
	children?: Child;
	/** 失敗した子の代わりに表示する。`reset` を呼ぶと子を作り直す。 */
	fallback: (error: unknown, reset: () => void) => Child;
	/** 失敗を記録する。 */
	onError?: (error: unknown) => void;
};

/** 子の描画で投げられた例外を受け止める。`Fragment` と同じく実体は目印。 */
export const ErrorBoundary: Component<ErrorBoundaryProps> = Symbol.for("ruvo.boundary") as never;

export type SuspenseProps = {
	children?: Child;
	/** 子の読み込みが終わるまで代わりに表示する。 */
	fallback: Child;
};

/** 子が読み込みを待つ間、`fallback` を表示する。`Fragment` と同じく実体は目印。 */
export const Suspense: Component<SuspenseProps> = Symbol.for("ruvo.suspense") as never;

/** 読み込みを待つ部品が投げる合図。一番近い `Suspense` が受け止める。 */
export class Suspended extends Error {
	/** 読み込みの完了を知らせる状態を読む。`Suspense` が呼んで、描き直しを受け取る。 */
	readonly wait: () => void;

	constructor(wait: () => void = () => {}) {
		super(message("suspense.boundary"));
		this.wait = wait;
	}
}

/** [`memo`] が作る部品。 */
export type Memoized = { $$memo?: (before: any, next: any) => boolean };

/** 関数ではない部品(クラス)が、呼べる関数への変換を持つための印。 */
export type Adaptable = { $$adapt?: (type: any) => Component };

/** 部品を、属性を渡して呼べる関数にする。関数の部品はそのまま返す。 */
export function callable<P>(type: Component<P>): Component<P> {
	const adapt = (type as Adaptable).$$adapt;

	return adapt ? adapt(type) : type;
}

/** 属性ごとの値が、すべて同じ参照かを返す。 */
function shallowEqual(before: Record<string, unknown>, next: Record<string, unknown>): boolean {
	const names = Object.keys(next);

	return (
		names.length === Object.keys(before).length &&
		names.every((name) => Object.hasOwn(before, name) && Object.is(before[name], next[name]))
	);
}

/**
 * 属性が変わらない間は評価し直さない部品を作る。配列とオブジェクトも参照で比べるので、
 * 中身を書き換えずに新しい値を渡す。`equal` で比べ方を指定できる。
 */
export function memo<P>(
	component: Component<P>,
	equal: (before: P, next: P) => boolean = shallowEqual as never,
): Component<P> {
	const wrapper = (props: P): Child => callable(component)(props);

	// コードを保存しても state を引き継げるように、元の部品の識別子を使う。
	Object.defineProperty(wrapper, "$$ruvo", {
		get: () => (component as { $$ruvo?: string }).$$ruvo,
	});

	return Object.assign(wrapper, { $$memo: equal });
}

/** JSX 要素を作る。 */
/**
 * 部品の中の部分ごとの指定。`classNames` はクラスを足し、`styles` は部品が決めた宣言より優先する。
 * 指定した部分を Ruvo が描く。別の画面で開く OS の部品を併用できる場合がある。
 */
export type Parts<Slot extends string> = {
	classNames?: Partial<Record<Slot, string>>;
	styles?: Partial<Record<Slot, Style>>;
};

/** 部品が持つ部分の名前と、その要素のクラス。 */
export type PartTable = {
	$$parts?: Record<string, string>;
	$$native?: boolean;
	/** 指定した部分を Ruvo が描くまま、別の部分で OS の表示を使えるか。 */
	$$keepNative?: (props: VNode["props"], parts: readonly string[]) => boolean;
};

/** 部品に部分の指定を受け付けさせる。`native` は `native` の指定を持つ部品で `true` にする。 */
export function withParts(
	component: unknown, parts: Record<string, string>, native = false,
	keepNative?: PartTable["$$keepNative"],
): void {
	Object.assign(component as PartTable, {
		$$parts: parts, $$native: native, $$keepNative: keepNative,
	});
}

export function jsx(type: VNode["type"], props: Record<string, any>, key?: Key): VNode {
	return { type, props, key: key ?? null };
}

export const jsxs: typeof jsx = jsx;

/**
 * `<Text {...props} key="a">` のように、属性の展開より後に key を書いた JSX が呼ぶ。
 * key は属性の中に、子は 3 番目以降の引数に入って届く。
 */
export function createElement(
	type: VNode["type"],
	props: Record<string, any> | null,
	...children: Child[]
): VNode {
	const { key, ...rest } = props ?? {};

	if (children.length === 1) {
		rest.children = children[0];
	} else if (children.length > 1) {
		rest.children = children;
	}

	return { type, props: rest, key: key ?? null };
}

/** React Native の `PressEvent` と同じ名前の値。 */
export type NativePressEvent = {
	identifier: number;
	/** 要素の左上からの位置。 */
	locationX: number;
	locationY: number;
	/** 画面の左上からの位置。 */
	pageX: number;
	pageY: number;
	force: number;
	timestamp: number;
	/** 画面に触れているすべての点。Responder の通知だけが持ち、ほかは空。 */
	touches: ReadonlyArray<Omit<NativePressEvent, "touches" | "changedTouches">>;
	changedTouches: ReadonlyArray<Omit<NativePressEvent, "touches" | "changedTouches">>;
};

export type PointerEvent = {
	type: string;
	pointerId: number;
	x: number;
	y: number;
	/** 通知先の左上からの位置と、通知先の大きさ。 */
	offsetX: number;
	offsetY: number;
	width: number;
	height: number;
	pointerType: "mouse" | "touch" | "pen";
	/** ペンの筆圧。0 から 1。ペン以外は 0。 */
	pressure: number;
	/** ペンの傾き(度)。画面に垂直なら 0 で、右と手前へ倒すと正になる。 */
	tiltX: number;
	tiltY: number;
	button: number;
	/** React Native と同じ名前の値。 */
	readonly nativeEvent: NativePressEvent;
	stopPropagation(): void;
	preventDefault(): void;
};

/** 2本の指かトラックパッドによる拡大と回転。 */
export type GestureEvent = {
	type: string;
	/** 操作の中央。 */
	x: number;
	y: number;
	/** 始めたときを 1 とする倍率。 */
	scale: number;
	/** 始めたときからの角度。時計回りの度。 */
	rotation: number;
	/** React Native と同じ名前の値。 */
	readonly nativeEvent: NativePressEvent;
	stopPropagation(): void;
	preventDefault(): void;
};

export type ClickEvent = {
	type: string;
	x: number;
	y: number;
	/** React Native と同じ名前の値。 */
	readonly nativeEvent: NativePressEvent;
	stopPropagation(): void;
	preventDefault(): void;
};
export type FocusEvent = { type: string; stopPropagation(): void; preventDefault(): void };
export type KeyEvent = {
	type: string;
	key: string;
	code: string;
	repeat: boolean;
	shiftKey: boolean;
	ctrlKey: boolean;
	altKey: boolean;
	metaKey: boolean;
	stopPropagation(): void;
	preventDefault(): void;
};
export type ScrollEvent = {
	type: string;
	left: number;
	top: number;
	stopPropagation(): void;
	preventDefault(): void;
};
export type InputEvent = {
	type: string;
	value: string;
	stopPropagation(): void;
	preventDefault(): void;
};

/** 要素自身か、その擬似要素の CSS アニメーション。待ち時間を除いた秒数を返す。 */
export type AnimationEvent = {
	type: "animationend" | "animationcancel";
	animationName: string;
	elapsedTime: number;
	pseudoElement: "" | "::before" | "::after";
};

/** CSS の遷移は、実際に変わったプロパティごとに通知する。待ち時間を除いた秒数を返す。 */
export type TransitionEvent = {
	type: "transitionend" | "transitioncancel";
	propertyName: string;
	elapsedTime: number;
	pseudoElement: "" | "::before" | "::after";
};

/** 自身と子孫の動きがすべて終わったときに、依頼した番号を返す。 */
export type MotionEndEvent = { type: "motionend"; token: number };

/** 要素を配置した位置と大きさ。`x` と `y` は親の左上から数える。 */
export type LayoutEvent = {
	type: string;
	x: number;
	y: number;
	width: number;
	height: number;
	/** React Native と同じ名前の値。 */
	readonly nativeEvent: { layout: { x: number; y: number; width: number; height: number } };
};

/** 四辺の幅(px)。数を一つだけ書くと四辺に使う。 */
export type EdgeInsets = number | { top?: number; right?: number; bottom?: number; left?: number };

export type Style = string | Record<string, string | number | null | undefined>;

export type Role =
	| "button"
	| "link"
	| "checkbox"
	| "radio"
	| "switch"
	| "tab"
	| "slider"
	| "heading"
	| "img"
	| "progressbar"
	| "dialog"
	| "alertdialog"
	| "tablist"
	| "radiogroup"
	| "alert"
	| "status"
	| "combobox"
	| "grid"
	| "group"
	| "list"
	| "listitem"
	| "menu"
	| "menubar"
	| "menuitem"
	| "search"
	| "spinbutton"
	| "summary"
	| "table"
	| "timer"
	| "toolbar"
	| "tree"
	| "treeitem"
	| "none";

/** React Native の `accessibilityRole` で使う名前。`Role` の名前も書ける。 */
export type AccessibilityRole =
	| Role
	| "adjustable"
	| "header"
	| "image"
	| "imagebutton"
	| "keyboardkey"
	| "tabbar"
	| "text"
	| "togglebutton";

/** 支援技術のメニューから選べる操作。`name` をアプリが受け取り、`label` を利用者に見せる。 */
export type AccessibilityAction = {
	/** 好きな名前か、標準の操作の `activate`、`increment`、`decrement`、`escape`、`magicTap`。 */
	name: string;
	label?: string;
};

/** 支援技術の操作のイベント。 */
export type AccessibilityActionEvent = { readonly nativeEvent: { actionName: string } };

/** 読み上げと支援技術の属性。`aria-*` と React Native の名前の両方があれば `aria-*` を使う。 */
type AccessibilityProps = {
	/** `true` は中の文字をまとめて一つの要素として読ませ、`false` はこの要素だけを読み上げから外す。 */
	accessible?: boolean;
	/** `aria-label` と同じ。 */
	accessibilityLabel?: string;
	/** `aria-description` と同じ。 */
	accessibilityHint?: string;
	/** `role` と同じ。 */
	accessibilityRole?: AccessibilityRole;
	/** 状態。`aria-disabled` などをまとめて書く。 */
	accessibilityState?: {
		disabled?: boolean;
		selected?: boolean;
		checked?: boolean | "mixed";
		busy?: boolean;
		expanded?: boolean;
	};
	/** 値。`aria-valuemin` などをまとめて書く。 */
	accessibilityValue?: { min?: number; max?: number; now?: number; text?: string };
	/** `aria-live` と同じ。`none` は `off` にあたる。 */
	accessibilityLiveRegion?: "none" | "polite" | "assertive";
	/** `aria-hidden` と同じ。 */
	accessibilityElementsHidden?: boolean;
	/** `aria-modal` と同じ。 */
	accessibilityViewIsModal?: boolean;
	/** `aria-labelledby` と同じ。配列でも書ける。 */
	accessibilityLabelledBy?: string | string[];
	/** `lang` と同じ。 */
	accessibilityLanguage?: string;
	/** `yes` は `accessible`、`no` は `accessible={false}`、`no-hide-descendants` は `aria-hidden` と同じ。 */
	importantForAccessibility?: "auto" | "yes" | "no" | "no-hide-descendants";
	/** 支援技術から選べる操作。選ばれると `onAccessibilityAction` を呼ぶ。 */
	accessibilityActions?: readonly AccessibilityAction[];
	/** 中の要素を読む順。`id` を並べる。書かなかった要素は読まない。 */
	accessibilityOrder?: readonly string[];
	/** `accessibilityActions` の操作が選ばれたとき。 */
	onAccessibilityAction?: (event: AccessibilityActionEvent) => void;
	/** 支援技術で押したとき。書くと、代わりに `onClick` を呼ばない。 */
	onAccessibilityTap?: () => void;
	/** 支援技術の「閉じる」の操作。中の要素での操作も受け取る。 */
	onAccessibilityEscape?: () => void;
	/** VoiceOver の、2本の指のダブルタップ。iOS だけで呼ぶ。 */
	onMagicTap?: () => void;
	/** 読み上げる名前にする要素の `id`。空白で区切って複数を書ける。 */
	"aria-labelledby"?: string;
	/** 兄弟の要素を読み上げから外し、この中だけを読む。 */
	"aria-modal"?: boolean;
	/** 内容を更新している途中か。 */
	"aria-busy"?: boolean;
	/** 読み上げる言語(`ja-JP` など)。中の要素にも効く。 */
	lang?: string;
	/** 自動テストが要素を探すときの名前。読み上げの対象になる要素にだけ付く。 */
	testID?: string;
};

/** `ref` で受け取る、表示中の要素への操作。要素が画面から消えると `ref` は `null` に戻る。 */
export type ElementHandle = {
	/** フォーカスを移す。押せる要素と入力欄だけが受け取る。 */
	focus(): void;
	/** この要素にフォーカスがあれば外す。 */
	blur(): void;
	/** スクロールする要素の位置を px で指定する。省いた方向は変えない。`animated` は滑らかに移る。 */
	scrollTo(position: { x?: number; y?: number; animated?: boolean }): void;
	/** スクロールする要素を、下端と右端まで動かす。 */
	scrollToEnd(options?: { animated?: boolean }): void;
	/** スクロールバーを少しの間出す。 */
	flashScrollIndicators(): void;
	/** 親の左上からの位置、大きさ、画面の左上からの位置を調べる。次の配置の後に呼ぶ。 */
	measure(
		callback: (x: number, y: number, width: number, height: number, pageX: number, pageY: number) => void,
	): void;
	/** 画面の左上からの位置と大きさを調べる。 */
	measureInWindow(callback: (x: number, y: number, width: number, height: number) => void): void;
	/** ほかの要素の左上からの位置と大きさを調べる。 */
	measureLayout(
		relativeTo: ElementHandle,
		callback: (x: number, y: number, width: number, height: number) => void,
	): void;
};

/** `useRef<ElementHandle | null>(null)` の値か、要素を受け取る関数。 */
export type ElementRef = { current: ElementHandle | null } | ((element: ElementHandle | null) => void);

type BaseProps = AccessibilityProps & {
	key?: Key;
	ref?: ElementRef;
	class?: string;
	className?: string;
	/** 読み上げる名前。アイコンだけのボタンにも指定できる。 */
	"aria-label"?: string;
	/** 装飾目的の部分を読み上げ対象から外す。 */
	"aria-hidden"?: boolean;
	/** 支援技術へ伝える役割と状態。 */
	role?: Role;
	"aria-checked"?: boolean | "mixed";
	"aria-pressed"?: boolean;
	"aria-selected"?: boolean;
	"aria-expanded"?: boolean;
	"aria-disabled"?: boolean;
	"aria-level"?: number;
	"aria-valuemin"?: number;
	"aria-valuemax"?: number;
	"aria-valuenow"?: number;
	"aria-valuetext"?: string;
	"aria-description"?: string;
	"aria-live"?: "off" | "polite" | "assertive";
	/** 要素を見分ける名前。`aria-labelledby` や `nextFocusDown` から指し、OS の自動テストにも渡す。 */
	id?: string;
	/** `id` の React Native での名前。両方を書くと `id` を使う。 */
	nativeID?: string;
	/**
	 * 触れる操作の届き方。`none` は自分も中も受け取らず、後ろの要素へ通す。`box-none` は自分だけ、
	 * `box-only` は中の要素だけが受け取らない。省略すると `auto`。
	 */
	pointerEvents?: "auto" | "none" | "box-none" | "box-only";
	/** 触れられる範囲を、見た目の外側へ広げる幅(px)。 */
	hitSlop?: EdgeInsets;
	/** 押したまま指がずれても、離したときにクリックにする外側の幅(px)。省略すると 0。 */
	pressRetentionOffset?: EdgeInsets;
	/** 長押しと判断するまでの時間(ミリ秒)。省略すると 500。中の要素にも効く。 */
	delayLongPress?: number;
	/** キーボードでフォーカスを移せるか。省略すると、ボタンや入力欄など操作できる要素だけ移せる。 */
	focusable?: boolean;
	/** `0` は `focusable`、`-1` は `focusable={false}` と同じ。 */
	tabIndex?: 0 | -1;
	/** 矢印キーと Tab で次に移る要素の `id`。 */
	nextFocusDown?: string;
	nextFocusUp?: string;
	nextFocusLeft?: string;
	nextFocusRight?: string;
	nextFocusForward?: string;
	/** 操作を止める。子の要素も操作できなくなる。 */
	disabled?: boolean;
	/**
	 * 簡略化した指定。優先順位は CSS ファイル(`!important` を除く) < 簡略化した指定 < `style`。
	 * 数値の長さは px。
	 */
	center?: boolean;
	gap?: number | string;
	padding?: number | string;
	/** 文字の大きさ。子の文字にも継承する。 */
	size?: number | string;
	weight?: "normal" | "medium" | "semibold" | "bold" | number;
	style?: Style;
	children?: Child;
	/** クリックまたはタップ。 */
	onPress?: (event: ClickEvent) => void;
	onClick?: (event: ClickEvent) => void;
	onLongPress?: (event: ClickEvent) => void;
	/** 押し始めた。無効な要素とスクロールを止めた指では呼ばない。 */
	onPressIn?: (event: PointerEvent) => void;
	/** 離したか、スクロールなどで押す操作が取り消された。 */
	onPressOut?: (event: PointerEvent) => void;
	/** マウスが要素の上に入ったときと、外へ出たとき。中の要素へ移っても呼ばない。 */
	onPointerEnter?: (event: PointerEvent) => void;
	onPointerLeave?: (event: PointerEvent) => void;
	/** `onPointerEnter` と `onPointerLeave` の React Native での名前。 */
	onHoverIn?: (event: PointerEvent) => void;
	onHoverOut?: (event: PointerEvent) => void;
	/** 指かペンの操作だけで呼ぶ。マウスも受け取るときは `onPointerDown` などを使う。 */
	onTouchStart?: (event: PointerEvent) => void;
	onTouchMove?: (event: PointerEvent) => void;
	onTouchEnd?: (event: PointerEvent) => void;
	onTouchCancel?: (event: PointerEvent) => void;
	/** 配置した位置か大きさが変わるたびに呼ぶ。最初の配置でも呼ぶ。 */
	onLayout?: (event: LayoutEvent) => void;
	/** 要素自身の CSS アニメーションが終了したとき、または途中で取り消されたとき。 */
	onAnimationEnd?: (event: AnimationEvent) => void;
	onAnimationCancel?: (event: AnimationEvent) => void;
	/** 要素自身の CSS の遷移が終了したとき、または途中で取り消されたとき。 */
	onTransitionEnd?: (event: TransitionEvent) => void;
	onTransitionCancel?: (event: TransitionEvent) => void;
	/** 退場ごとに新しい正の安全な整数を付ける。属性を外すと通知を取り消す。 */
	"data-ruvo-motion-end"?: number;
	/** 子孫を含め、遅延中の動きも待つ。無限ループと一時停止を除き、依頼ごとに一度だけ呼ぶ。 */
	onMotionEnd?: (event: MotionEndEvent) => void;
	/** 右クリック、指の長押し、メニューのキー。使ったら `preventDefault` を呼ぶ。 */
	onContextMenu?: (event: ClickEvent) => void;
	onPointerDown?: (event: PointerEvent) => void;
	onPointerMove?: (event: PointerEvent) => void;
	onPointerUp?: (event: PointerEvent) => void;
	onPointerCancel?: (event: PointerEvent) => void;
	/** 拡大と回転を始めた。`preventDefault` を呼ぶと、2本の指をスクロールより優先する。 */
	onGestureStart?: (event: GestureEvent) => void;
	onGestureChange?: (event: GestureEvent) => void;
	onGestureEnd?: (event: GestureEvent) => void;
	onFocus?: (event: FocusEvent) => void;
	onBlur?: (event: FocusEvent) => void;
	onKeyDown?: (event: KeyEvent) => void;
	onKeyUp?: (event: KeyEvent) => void;
	onScroll?: (event: ScrollEvent) => void;
	/** 上端より下へ引いて離した。引くと跳ね返る環境だけで届く。 */
	onRefresh?: () => void;
} & ResponderProps;

/**
 * 指の操作をどの要素が受け持つかを決める。受け持つ間、その指ではスクロールしない。
 * `true` を返した要素が受け持ち、`Capture` は外側の要素から先に尋ねる。
 */
export type ResponderProps = {
	onStartShouldSetResponder?: (event: PointerEvent) => boolean;
	onStartShouldSetResponderCapture?: (event: PointerEvent) => boolean;
	onMoveShouldSetResponder?: (event: PointerEvent) => boolean;
	onMoveShouldSetResponderCapture?: (event: PointerEvent) => boolean;
	/** 受け持ち始めた。 */
	onResponderGrant?: (event: PointerEvent) => void;
	/** ほかの要素が受け持っていて、譲らなかった。 */
	onResponderReject?: (event: PointerEvent) => void;
	/** 受け持つ間に、指が触れた、動いた、離れた。 */
	onResponderStart?: (event: PointerEvent) => void;
	onResponderMove?: (event: PointerEvent) => void;
	onResponderEnd?: (event: PointerEvent) => void;
	/** すべての指が離れた。 */
	onResponderRelease?: (event: PointerEvent) => void;
	/** ほかの要素か OS に操作を取られた。 */
	onResponderTerminate?: (event: PointerEvent) => void;
	/** ほかの要素が受け持とうとしている。`false` を返すと譲らない。省略すると譲る。 */
	onResponderTerminationRequest?: (event: PointerEvent) => boolean;
};

/** 入力欄の制限と、表示したときの動き。 */
export type InputLimits = {
	/** 表示したときにフォーカスを移す。 */
	autoFocus?: boolean;
	/** 利用者が文字を変えられなくする。選択とコピーはできる。 */
	readOnly?: boolean;
	/** 利用者が入力できる長さの上限。HTML と同じく UTF-16 の単位で数える。 */
	maxLength?: number;
};

/** 入力欄ごとの、OS の入力の補助への希望。名前と値は HTML に合わせる。 */
export type InputHints = {
	/** 自動入力で入れてほしい値の種類。 */
	autoComplete?: AutoComplete;
	/** 画面のキーボードの確定キーに出す言葉。届くキーは `Enter` のまま。 */
	enterKeyHint?: "enter" | "done" | "go" | "next" | "previous" | "search" | "send";
	/** 自動で大文字にする所。 */
	autoCapitalize?: "none" | "sentences" | "words" | "characters";
	/** 綴りを自動で直すか。 */
	autoCorrect?: boolean;
};

/** `Input` と `TextArea` で使える、React Native の `TextInput` の props。 */
export type TextInputProps = {
	value?: string;
	/** `value` を指定しない欄の、最初の文字。後から変えても反映しない。 */
	defaultValue?: string;
	placeholder?: string;
	/** 案内の文字の色。省略すると、文字の色を薄くする。 */
	placeholderTextColor?: string;
	/** 入力が変わるたびに呼ぶ。新しい値は `event.value`。 */
	onChange?: (event: InputEvent) => void;
	/** `onChange` の以前の名前。両方を指定すると `onChange` だけを呼ぶ。 */
	onInput?: (event: InputEvent) => void;
	/** 入力が変わるたびに、新しい文字を渡して呼ぶ。`onChange` と両方指定できる。 */
	onChangeText?: (text: string) => void;
	/** `onKeyDown` の React Native の名前。両方を指定すると `onKeyDown` だけを呼ぶ。 */
	onKeyPress?: (event: KeyEvent) => void;
	/** 確定キーを押した。 */
	onSubmitEditing?: (event: InputEvent) => void;
	/** フォーカスを失って、入力を終えた。 */
	onEndEditing?: (event: InputEvent) => void;
	/** 選択範囲かキャレットが変わった。位置は UTF-16 の単位。 */
	onSelectionChange?: (event: SelectionEvent) => void;
	/** 選択範囲。`value` と一緒に指定する。 */
	selection?: { start: number; end?: number };
	/** 確定キーでの動き。省略すると1行の欄は `submit`、複数行の欄は `newline`。 */
	submitBehavior?: "submit" | "blurAndSubmit" | "newline";
	/** `false` は `readOnly` と同じ。 */
	editable?: boolean;
	/** フォーカスしたときに、全体を選ぶ。 */
	selectTextOnFocus?: boolean;
	/** フォーカスしたときに、文字を消す。 */
	clearTextOnFocus?: boolean;
	/** キャレットの色。CSS の `caret-color` と同じ。 */
	cursorColor?: string;
	/** キャレットを描かない。 */
	caretHidden?: boolean;
	/** `true` は文字を隠す。`type="password"` と同じ。 */
	secureTextEntry?: boolean;
	/** キーボードの種類。`type`、`inputMode`、`keyboardType` の順で、最初の指定を使う。 */
	inputMode?: "text" | "decimal" | "numeric" | "tel" | "search" | "email" | "url";
	keyboardType?:
		| "default" | "email-address" | "numeric" | "number-pad" | "decimal-pad"
		| "phone-pad" | "url" | "web-search";
	/** `enterKeyHint` の React Native の名前。両方あれば `enterKeyHint` を使う。 */
	returnKeyType?: "default" | "done" | "go" | "next" | "previous" | "search" | "send";
	/** `autoComplete` の React Native の名前。両方あれば `autoComplete` を使う。 */
	textContentType?:
		| "none" | "username" | "password" | "newPassword" | "oneTimeCode" | "name"
		| "givenName" | "familyName" | "emailAddress" | "telephoneNumber" | "URL"
		| "organizationName" | "fullStreetAddress" | "addressState" | "addressCity"
		| "postalCode" | "countryName" | "creditCardNumber";
};

export type SelectionEvent = {
	type: string;
	selection: { start: number; end: number };
	stopPropagation(): void;
	preventDefault(): void;
};

export type AutoComplete =
	| "off" | "username" | "current-password" | "new-password" | "one-time-code"
	| "name" | "given-name" | "family-name" | "email" | "tel" | "url" | "organization"
	| "street-address" | "address-level1" | "address-level2" | "postal-code" | "country-name"
	| "cc-number";

/** `svg` とその中の要素に書ける属性。`stroke-width` のような書き方も同じ意味になる。 */
type SvgAttribute =
	| "viewBox" | "width" | "height" | "x" | "y" | "color" | "fill" | "stroke" | "strokeWidth"
	| "strokeLinecap" | "strokeLinejoin" | "strokeMiterlimit" | "strokeDasharray"
	| "strokeDashoffset" | "strokeOpacity" | "fillOpacity" | "fillRule" | "clipPath" | "clipRule"
	| "stroke-width" | "stroke-linecap" | "stroke-linejoin" | "stroke-miterlimit"
	| "stroke-dasharray" | "stroke-dashoffset" | "stroke-opacity" | "fill-opacity" | "fill-rule"
	| "clip-path" | "clip-rule" | "stop-color" | "stop-opacity" | "stopColor" | "stopOpacity"
	| "vectorEffect" | "opacity" | "transform" | "d" | "points" | "pathLength" | "cx" | "cy" | "r"
	| "rx" | "ry" | "x1" | "y1" | "x2" | "y2" | "fx" | "fy" | "offset" | "href" | "mask"
	| "gradientUnits" | "gradientTransform" | "spreadMethod" | "clipPathUnits" | "maskUnits"
	| "preserveAspectRatio";

export type SvgProps = BaseProps & { [name in SvgAttribute]?: string | number } & {
	id?: string;
	xmlns?: string;
	/** 中身を SVG の文字列で書く。 */
	innerHTML?: string;
	dangerouslySetInnerHTML?: { __html: string };
};

/** `svg` と、その中に置ける要素の名前。 */
type SvgTag =
	| "svg" | "g" | "path" | "circle" | "rect" | "line" | "polyline" | "polygon" | "ellipse"
	| "defs" | "clipPath" | "linearGradient" | "radialGradient" | "stop" | "use" | "symbol"
	| "mask" | "title" | "desc";

/** `Image` の読み込みの成功。 */
export type ImageLoadEvent = { width: number; height: number };

/** 文字の大きさと、選んだ範囲の見た目。`Text`、`Input`、`TextArea` で使う。 */
export type FontScaling = {
	/** OS の文字サイズの設定を反映するか。省略すると `true`。子の文字にも継承する。 */
	allowFontScaling?: boolean;
	/** OS の文字サイズの倍率の上限。1 以上。子の文字にも継承する。 */
	maxFontSizeMultiplier?: number;
	/** 選んだ範囲の背景の色。透ける色を指定する。 */
	selectionColor?: string;
};

/** `Text` の行数と選択。 */
export type TextLines = {
	/** 表示する行数の上限。超える分は切り、末尾を「…」にする。0 か省略は上限なし。 */
	numberOfLines?: number;
	/** 切った所の見せ方。省略すると `tail`(末尾に「…」)。`clip` は「…」を付けない。 */
	ellipsizeMode?: "tail" | "clip";
	/** 利用者が文字を選べるか。省略すると親に従う(画面の文字は選べる)。 */
	selectable?: boolean;
};

export type ElementProps = { [name in SvgTag]: SvgProps } & {
	view: BaseProps;
	text: BaseProps & TextLines & FontScaling;
	button: BaseProps;
	input: BaseProps & InputHints & InputLimits & FontScaling & TextInputProps & {
		type?: "text" | "password" | "number" | "email" | "url" | "tel" | "search";
	};
	textarea: BaseProps & InputHints & InputLimits & FontScaling & TextInputProps & {
		/** 初めの高さの行数。省略すると 2。 */
		rows?: number;
		/** `rows` の React Native の名前。 */
		numberOfLines?: number;
	};
	image: BaseProps & {
		src: string;
		alt?: string;
		/** 表示できるようになったときに、画像の大きさを受け取る。 */
		onLoad?: (event: ImageLoadEvent) => void;
		/** 読み込みに失敗したときに呼ぶ。理由は記録に出る。 */
		onError?: () => void;
	};
};

export declare namespace JSX {
	type Element = VNode;
	type ElementType = string | Component | (new (props: any) => { render(): unknown });
	interface ElementChildrenAttribute {
		children: {};
	}
	interface IntrinsicAttributes {
		key?: Key;
	}
	interface IntrinsicElements extends ElementProps {}
}
