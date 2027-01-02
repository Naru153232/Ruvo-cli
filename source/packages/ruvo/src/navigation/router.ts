// ruvo/router の公開 API。アプリ内の画面履歴を通常の SDK ツリーへ変換する。
import { message } from "ruvo/messages";
import { getViewport, onAppEvent, useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import { Platform } from "ruvo/environment";
import { localeDirection, systemLocale } from "ruvo/locale";
import { host } from "ruvo/operation";
import { PanResponder } from "ruvo/pan-responder";
import type { Child, KeyEvent, TransitionEvent, VNode } from "ruvo/jsx-runtime";
import { untracked } from "ruvo/reactive";
import { state, useEffect, useLayoutEffect, useRef, useState } from "ruvo/state";
import { EXIT_LIMIT, useMotionEnd } from "ruvo/timer";
import type { MotionEndProps } from "ruvo/timer";
import { runtime } from "ruvo/runtime";
import type { State } from "ruvo/runtime";
import { connectHistory, initialPage } from "ruvo/history";
import type { HistorySync } from "ruvo/history";
import {
	back, isFull, modalSteps, navigate, restore, snapshot, stack, start, top,
} from "ruvo/navigation";
import type { Action, Entry, Navigation, NavigationSnapshot } from "ruvo/navigation";
import { forgetHistory, keepHistory } from "ruvo/restore";
import type { Keeper } from "ruvo/restore";
import {
	definitions, formatPath, linkPath, match, screenClassName, screenPreset, tabRouters,
} from "ruvo/routes";
import type {
	ArgumentsFor, CustomScreenAnimation, Definition, Match, Path, ScreenAnimation,
} from "ruvo/routes";

export { Screen } from "ruvo/routes";
export { screenAnimation } from "ruvo/routes";
export type {
	CustomScreenAnimation, Route, RouteParams, ScreenAnimation, ScreenAnimationSpec, ScreenKeyframes,
} from "ruvo/routes";
export type { NavigationSnapshot } from "ruvo/navigation";

export type RouterProps = {
	children: Child;
	initialPath?: string;
	history?: boolean;
	linkPrefixes?: readonly string[];
	animation?: ScreenAnimation;
	/** 画面の出入りにかける時間(ミリ秒)。`Screen` の指定が優先する。 */
	animationDuration?: number;
	/** 端から指を動かして戻れるか。省略すると iOS だけ戻れる。`Screen` の指定が優先する。 */
	gestureEnabled?: boolean;
	className?: string;
	onChange?: (snapshot: NavigationSnapshot) => void;
};

type Session = {
	nav: State<Navigation>;
	routes: Definition[];
	prefixes: readonly string[];
	web?: HistorySync;
	keeper?: Keeper;
	/** 一度でも表示したか。後から保存を有効にした場合は、以前の記録を読み戻さない。 */
	started?: boolean;
	/** 最後にリンクで開いた画面。続けて届いたリンクは、この画面を置き換える。 */
	linked?: number;
};
/** 表示中の Router。先に描かれた部品も、表示が確定した時点でパスを読み直せるようにする。 */
const active = state<Session | undefined>(undefined);

/** タブバーが持つ開始パス。表示中のバーごとに一つ入る。 */
const tabBars = new Set<readonly string[]>();

/**
 * タブの開始パスを知らせる。リンクや `push` でそのパスへ移ると、画面を積まずにタブを切り替える。
 * 戻り値で解除する。
 */
export function declareTabs(paths: readonly string[]): () => void {
	tabBars.add(paths);
	return () => {
		tabBars.delete(paths);
	};
}

/** `path` がタブの開始パスか。 */
function isTab(path: string): boolean {
	return [...tabBars].some((paths) => paths.includes(path));
}

/** タブを選び、その最初の画面まで戻した履歴を返す。 */
function openTab(nav: Navigation, path: string): Navigation {
	const selected = navigate(nav, "select", path);

	return back(selected, stack(selected).length - 1);
}

/** マウントされていない画面に対する操作を明示的に知らせる。 */
function session(): Session {
	if (!active.value) {
		throw new Error(message("router.none"));
	}

	return active.value;
}

/** アプリ側の指定ミスは、画面を変更する前に伝える。 */
function required(routes: Definition[], path: string): Match {
	const target = match(routes, path);

	if (!target) {
		throw new RangeError(message("router.unknown"));
	}

	return target;
}

/** 履歴も画面も、同じ操作の結果を反映する。 */
function move(action: Action, path: string, params?: Readonly<Record<string, string>>): void {
	untracked(() => {
		const owner = session();
		const target = required(owner.routes, formatPath(path, params));

		if (owner.web?.defer(() => move(action, target.path))) {
			return;
		}

		const before = owner.nav.value;
		const toTab = (action === "push" || action === "replace") && isTab(target.path);
		const next = toTab ? openTab(before, target.path) : navigate(before, action, target.path);

		if (before === next) {
			return;
		}

		const mode = action === "select" || toTab ? "reset" : action === "replace" ? "replace" : "push";

		owner.web?.write(next, mode);
		owner.nav.value = next;
	});
}

/**
 * ブラウザに対応する履歴がなければ、アプリの画面だけを戻す。
 * 戻る数は、順番待ちの後でも正しくなるよう、実行するときの履歴から求める。
 */
function goBack(owner: Session, count: (nav: Navigation) => number): boolean {
	return untracked(() => stepBack(owner, count));
}

/** `goBack` の本体。 */
function stepBack(owner: Session, count: (nav: Navigation) => number): boolean {
	if (owner.web?.defer(() => goBack(owner, count))) {
		return true;
	}

	const before = owner.nav.value;
	const steps = count(before);
	const next = back(before, steps);

	if (before === next) {
		return false;
	}

	if (!owner.web?.back(steps)) {
		owner.web?.write(next, "reset");
		owner.nav.value = next;
	}

	return true;
}

/** 画面のイベントやアプリ側のリンク処理から利用する操作。 */
export const router = {
	/** 符号化済みの現在のパス。マウントされていなければ未定義。 */
	get current(): string | undefined {
		return active.value && top(active.value.nav.value).path;
	},
	/** 表示中のタブの開始パス。マウントされていなければ未定義。 */
	get tab(): string | undefined {
		const nav = active.value?.nav.value;

		return nav && nav.tabs[nav.selected].name;
	},
	/** 現在のタブに戻れる画面があるかを返す。 */
	get canGoBack(): boolean {
		return !!active.value && stack(active.value.nav.value).length > 1;
	},
	/** 呼び出し元の画面を残して進む。 */
	push<const P extends Path>(path: P, ...args: ArgumentsFor<P>): void {
		move("push", path, args[0]);
	},
	/** 現在の画面を破棄し、同じ位置に新しい画面を置く。 */
	replace<const P extends Path>(path: P, ...args: ArgumentsFor<P>): void {
		move("replace", path, args[0]);
	},
	/** 現在のタブから一つ戻る。先頭であれば false。 */
	back(): boolean {
		return untracked(() => !!active.value && goBack(active.value, () => 1));
	},
	/** 現在のタブを最初の画面まで戻す。すでに最初の画面なら false。 */
	popToTop(): boolean {
		return untracked(() => {
			const owner = active.value;

			return !!owner && goBack(owner, (nav) => stack(nav).length - 1);
		});
	},
	/** 指定した開始パスを持つタブを選ぶ。初回だけタブを作る。 */
	select<const P extends Path>(path: P, ...args: ArgumentsFor<P>): void {
		move("select", path, args[0]);
	},
	/** 全画面のモーダルを開く。 */
	present<const P extends Path>(path: P, ...args: ArgumentsFor<P>): void {
		move("present", path, args[0]);
	},
	/** 一番手前のモーダルを閉じる。その中で開いた画面も閉じる。 */
	dismiss(): boolean {
		return untracked(() => !!active.value && goBack(active.value, modalSteps));
	},
	/** 外部から渡されたリンクを検証し、対応する画面だけを開く。 */
	open(url: string): boolean {
		const owner = untracked(() => active.value);

		if (!owner) {
			return false;
		}

		const path = linkPath(url, owner.prefixes);
		const target = path && match(owner.routes, path);

		if (!target) {
			return false;
		}

		move("push", target.path);
		return true;
	},
	/** JSON にできる移動履歴を取り出す。 */
	snapshot(): NavigationSnapshot {
		return snapshot(session().nav.value);
	},
	/** 保存した全履歴を検証してから入れ替える。拒否した場合は現在の画面を維持する。 */
	restore(value: unknown): boolean {
		return untracked(() => {
			if (!active.value) {
				return false;
			}

			const next = restore(value, active.value.routes, active.value.nav.value);

			if (!next) {
				return false;
			}

			if (active.value.web?.defer(() => router.restore(value))) {
				return true;
			}

			active.value.web?.write(next, "reset");
			active.value.nav.value = next;
			return true;
		});
	},
};

// 上下のタブバーが同じ操作を使う。画面の履歴は Router だけが持つ。
tabRouters.set(Router, {
	declare: declareTabs,
	/** 表示中のタブを追跡する。 */
	get selected() {
		return router.tab;
	},
	/** 選び直したときだけ、そのタブの最初の画面に戻る。 */
	select(next) {
		if (next === router.tab) {
			router.popToTop();
		} else {
			router.select(next as Path);
		}
	},
});

/** OS の戻るキーとモーダルを閉じる Escape は、操作できたときだけ消費する。 */
function handleKey(event: KeyEvent): void {
	if (event.repeat) {
		return;
	}

	if ((event.key === "GoBack" && router.back()) || (event.key === "Escape" && router.dismiss())) {
		event.preventDefault();
	}
}

/**
 * OS が渡したリンクを開く。ほかのアプリも送れるので、許可した接頭辞のない値は使わない。
 * 同じ画面を表示中なら、重ねて追加しない。リンクだけで画面を増やし続けられないよう、
 * リンクで開いた画面が手前にある間と、画面数が上限のときは、手前の画面を置き換える。
 */
function receiveLink(owner: Session): boolean {
	const url = runtime.link;

	runtime.link = undefined;

	if (typeof url !== "string" || /^[/#]/.test(url)) {
		return false;
	}

	const path = linkPath(url, owner.prefixes);
	const target = path && match(owner.routes, path);

	if (!target) {
		return false;
	}

	owner.keeper?.skip();

	if (!owner.web?.defer(() => showLink(owner, target.path))) {
		showLink(owner, target.path);
	}

	return true;
}

/** リンクの画面を、表示中の画面に合わせて追加するか置き換える。 */
function showLink(owner: Session, path: string): void {
	const nav = owner.nav.value;
	const shown = top(nav);

	if (shown.path !== path) {
		move(shown.key === owner.linked || isFull(nav) ? "replace" : "push", path);
		// タブの画面は、次のリンクで置き換えない。
		owner.linked = isTab(path) ? undefined : top(owner.nav.value).key;
	}
}

/** TS で作った動きの、時間を指定しないときの長さ(ミリ秒)。 */
const CUSTOM_DURATION = 300;

/**
 * アプリの CSS の動きは長さが分からないので、時間の指定がなく、終了を通知できないホストでは
 * この間だけ画面を残す。速さは CSS の指定のままにする。
 */
const CSS_LINGER = 600;

/**
 * 終了の通知を待つときの打ち切りまでの余裕(ミリ秒)。画面の中の長い動きに引きずられて、
 * 移り変わりの後始末が遅れ続けないようにする。
 */
const SCREEN_LIMIT = 3000;

/** 一画面の動き。`spec` は TS で作った動き。 */
type Motion = { name: string; duration?: number; spec?: CustomScreenAnimation };

/** 画面に使う動きの指定。`Screen` の指定が `Router` より優先する。 */
function motionOf(route: Match, props: RouterProps): Motion {
	const { definition } = route;
	const animation = definition.animation ?? props.animation ?? "default";
	const duration = definition.animationDuration ?? props.animationDuration;

	if (typeof animation !== "string") {
		return {
			name: animation.name,
			duration: duration ?? animation.duration ?? CUSTOM_DURATION,
			spec: animation,
		};
	}

	const preset = screenPreset(animation);

	return { name: preset ?? animation, duration };
}

/** 新しく積んだ画面に付けるクラス。CSS の指定は、既定のクラスの上から style で重ねる。 */
function enterClass(name: string): string {
	if (name === "none") {
		return "";
	}

	return screenPreset(name) || screenClassName(name) ? `ruvo-screen-${name}` : "ruvo-screen-push";
}

/**
 * 前の画面も一緒に動かす指定。`pushed` は追加で下になる画面、`returned` は戻るときに
 * 帰ってくる画面に付ける。用意した動きでは `push-*` だけが動かす。
 */
function companionClass(name: string, kind: "pushed" | "returned"): string {
	const preset = screenPreset(name);

	if (preset) {
		return preset.startsWith("push-") ? `ruvo-screen-${kind}-${preset.slice(5)}` : "";
	}

	return screenClassName(name) ? `ruvo-screen-${kind}-${name}` : "";
}

/** TS で作った動きの、この画面で使う `animation` の値。 */
function specAnimation(motion: Motion, className: string, leaving: boolean): string | undefined {
	const { spec, name, duration } = motion;

	if (!spec || !className) {
		return undefined;
	}

	const phase = leaving ? "exit"
		: className === `ruvo-screen-${name}` ? "enter"
		: className === `ruvo-screen-pushed-${name}` ? "pushed"
		: className === `ruvo-screen-returned-${name}` ? "returned" : undefined;

	// 作っていない動きは、指定しない。
	if (!phase || !spec.css.includes(`@keyframes ${name}-${phase} `)) {
		return undefined;
	}

	const fill = phase === "exit" || phase === "pushed" ? "forwards" : "backwards";

	return `${name}-${phase} ${duration}ms ${spec.easing} ${fill}`;
}

/**
 * 戻るときに、取り除く画面を残して見せる時間(ミリ秒)。0 ならすぐに消す。
 * CSS の `animation` の値は逆向きの動きが分からないので、残さない。
 */
function exitTime(item: Entry, route: Match, props: RouterProps): number {
	const { name, duration } = motionOf(route, props);

	// Engine が動きを省く場合は、終わりも待たない。
	if (getViewport().reducedMotion) {
		return 0;
	}

	if (name === "default") {
		// default.css の長さと合わせる。
		return duration ?? (item.modal ? 300 : 250);
	}

	if (screenPreset(name)) {
		return duration ?? 250;
	}

	return screenClassName(name) ? duration ?? CSS_LINGER : 0;
}

/** `under` は下に残る画面、`leaving` は戻る画面、`tab` は切り替える前のタブの画面。 */
type Role = "" | "top" | "under" | "leaving" | "tab";

/** 指で戻している画面。`done` は戻る動き、`cancel` は元の位置へ戻る動き。 */
type Drag = { key: number; dx: number; phase: "drag" | "done" | "cancel" };

/** 指を離した後に、残りの距離を動かす時間(ミリ秒)。 */
const SETTLE = 200;

/** 残りの距離を動かす指定。アプリの CSS は変数で速さ、緩急、遅れを変える。 */
const SETTLING = `transform var(--ruvo-screen-settle-duration, ${SETTLE}ms) `
	+ "var(--ruvo-screen-settle-easing, ease-out) var(--ruvo-screen-settle-delay, 0ms)";

/**
 * OS の画面の移り変わりに任せられるなら、その種類を返す。iOS の標準の動きを指定していて、
 * Router が画面の幅と下端まで占めるときだけ任せる。OS は画面全体を動かすため。
 */
function systemMove(
	item: Entry, route: Match, props: RouterProps, back: boolean,
	area: { width: number; height: number },
): string | undefined {
	const { name, duration } = motionOf(route, props);
	const view = getViewport();

	// 画面の上の余白 (安全領域) の分は、狭くても画面全体とみなす。
	if (Platform.os !== "ios" || duration !== undefined || area.width < view.width - 1
		|| area.height < view.height - 100 || (name !== "default" && name !== "slide-right")) {
		return undefined;
	}

	if (item.modal) {
		return `${back ? "dismiss" : "present"}:${item.key}`;
	}

	return `${back ? "pop" : "push"}:${item.key}`;
}

/** 戻る操作を始められる、端からの幅(px)。 */
const EDGE = 24;

/** 指で戻す位置。指を離した後は、滑らかに動かす。 */
function dragStyle(drag: Drag | null, width: number, sign: number) {
	if (!drag) {
		return {};
	}

	const dx = drag.phase === "done" ? width : drag.phase === "cancel" ? 0 : drag.dx;

	return {
		transform: `translateX(${sign * dx}px)`,
		transition: drag.phase === "drag" ? undefined : SETTLING,
	};
}

/** 一度作った画面の中身。 */
type Content = { path: string; active: boolean; index: number; component: unknown; node: VNode };

/**
 * 画面の部品の要素。渡す値が同じ間は同じ要素を返し、遷移や指の動きのたびに
 * すべての画面を作り直さない。
 */
function content(
	cache: Map<number, Content>, key: number, route: Match, active: boolean, index: number,
): VNode {
	const { definition, path, params, query } = route;
	const found = cache.get(key);

	if (found && found.path === path && found.active === active && found.index === index
		&& found.component === definition.component) {
		return found.node;
	}

	const node = jsx(definition.component, {
		path, pattern: definition.pattern, params, query, active, canGoBack: index > 0,
	});

	cache.set(key, { path, active, index, component: definition.component, node });

	return node;
}

/** 非表示の画面は key と内部状態を保ち、描画・入力・読み上げから外す。 */
function screen(
	item: Entry, route: Match, visible: boolean, canGoBack: boolean, props: RouterProps,
	child: VNode, motion: string, role: Role,
	wait?: MotionEndProps & { onTransitionEnd?: (event: TransitionEvent) => void },
	drag: Drag | null = null, width = 0, sign = 1, system?: string, mover?: Motion,
): VNode {
	const own = motionOf(route, props);
	// 一緒に動く前の画面は、動かす側の画面の指定に合わせる。
	const used = mover ?? own;
	const { duration } = used;
	const { name } = own;
	// 空白を含む指定は、CSS の `animation` の値として画面に直接付ける。
	const custom = !own.spec && name !== "default" && name !== "none"
		&& !screenPreset(name) && !screenClassName(name);
	const made = specAnimation(used, motion, role === "leaving");
	const tabExit = role === "tab";
	const classes = [
		"ruvo-screen",
		item.modal ? "ruvo-modal" : "",
		motion,
		tabExit ? "ruvo-tab-pane ruvo-tab-leaving" : role ? "ruvo-transition" : "",
		role === "under" ? "ruvo-under" : "",
		role === "leaving" ? "ruvo-leaving" : "",
	];
	const shown = visible || role === "under" || role === "leaving";
	// iOS では指の動きに合わせて SDK が戻すので、OS の端のスワイプを使わない。
	const back = Platform.os === "ios" && !item.modal ? "drag" : true;

	return jsx("view", {
		className: classes.filter(Boolean).join(" "),
		"aria-hidden": visible ? undefined : true,
		pointerEvents: tabExit ? "none" : undefined,
		// 戻れる画面だけをホストに知らせる。操作中の遷移は画面のノード番号で区別する。
		ruvoBack: visible && canGoBack ? back : undefined,
		// ホストが OS のアニメーションで動かす。値が変わったときに一度だけ動く。
		ruvoTransition: visible ? system : undefined,
		// TS で作った動きの `@keyframes`。Engine がこの要素のアニメーションで使う。
		ruvoKeyframes: made ? used.spec!.css : undefined,
		style: {
			// タブの退場は通常の Tab と同じく、表示と動きの両方を CSS に任せる。
			display: tabExit ? undefined : shown ? "flex" : "none",
			width: "100%",
			height: "100%",
			animation: made ?? (visible && custom ? name : undefined),
			animationDuration: !tabExit && !made && duration !== undefined && (motion || custom)
				? `${duration}ms` : undefined,
			...(role === "top" ? dragStyle(drag, width, sign) : {}),
		},
		// この画面の動きが終わるのを Router が待つ間だけ付ける。
		...wait,
		children: child,
	}, item.key);
}

/** 表示が確定した後にだけ、外部からの操作とブラウザの履歴を結び付ける。 */
function bind(owner: Session, history: boolean): () => void {
	if (active.value && active.value !== owner) {
		throw new Error(message("router.single"));
	}

	active.value = owner;
	const unbindKey = onAppEvent("keydown", handleKey);
	const unbindLink = onAppEvent("link", (event) => {
		if (receiveLink(owner)) {
			event.preventDefault();
		}
	});

	if (history) {
		owner.web = connectHistory(
			() => owner.routes,
			() => owner.nav.value,
			(nav) => { owner.nav.value = nav; },
		);
		const initial = owner.nav.value;

		// 途中から有効にした場合は、いまの画面から保存を始める。
		if (owner.started) {
			runtime.historyRead = true;
		}

		// 読み取りを待つ間に利用者が移動していれば、その画面を保つ。
		owner.keeper = keepHistory((value) => {
			if (active.value === owner && owner.nav.value === initial) {
				router.restore(value);
			}
		});
	} else if (owner.started) {
		// ログアウトなどで保存を止めたときは、前の利用者の履歴も残さない。
		forgetHistory();
	}

	owner.started = true;
	receiveLink(owner);

	return () => {
		unbindKey();
		unbindLink();
		owner.keeper?.close();
		owner.keeper = undefined;
		owner.web?.close();
		owner.web = undefined;

		if (active.value === owner) {
			active.value = undefined;
		}
	};
}

/** Screen を登録し、表示中のタブの最後の画面だけを描画する。 */
export function Router(props: RouterProps): VNode {
	const routes = definitions(props.children);
	const history = props.history !== false;
	/** 直接リンクがなければ初期画面を表示する。 */
	const first = (): Navigation => start(required(routes, props.initialPath ?? "/").path);
	const [seed] = useState(() => (history && initialPage(routes)) || first());
	const nav = state(seed);
	const [owner] = useState<Session>(() => ({ nav, routes, prefixes: [] }));
	const present = nav.value;
	const valid = present.tabs.every((tab) => match(routes, tab.name)
		&& tab.stack.every((item) => match(routes, item.path)));
	// 保存で宣言を取り除いたときだけ、使えなくなった履歴を解消する。
	const current = valid ? present : first();

	// 画面の部品の最初の useEffect からも遷移できるよう、先に結び付ける。
	useLayoutEffect(() => {
		owner.routes = routes;
		owner.prefixes = props.linkPrefixes ?? [];

		if (!valid) {
			owner.web?.write(current, "reset");
			nav.value = current;
		}
	});
	useLayoutEffect(() => bind(owner, history), [owner, history]);
	useEffect(() => {
		owner.keeper?.save(JSON.stringify(snapshot(current)));
	}, [current, history]);
	useEffect(() => {
		props.onChange?.(snapshot(current));
	}, [current]);
	const shown = top(current);
	// 画面ごとの移り変わり。新しく積んだ画面は指定の動きで、前の画面に戻るときは薄く現れる。
	const [motions] = useState(() => new Map<number, string>());
	const isFirst = motions.size === 0;
	const last = useRef(shown);
	const selectedTab = current.tabs[current.selected];
	const tab = useRef(selectedTab.name);
	const [contents] = useState(() => new Map<number, Content>());
	const moving = useRef<{ kind: "push" | "pop" | "tab"; entry: Entry } | null>(null);
	const { reducedMotion } = useViewport();
	const tabMotion = !reducedMotion && host()?.hostInfo?.motionEnd === true;
	const drag = useRef<Drag | null>(null);
	const width = useRef(0);
	const height = useRef(0);
	// OS に任せた直近の移り変わり。
	const system = useRef<string | undefined>(undefined);
	const [, setFrame] = useState(0);
	/** 表示の状態を ref で変えたので、描き直す。 */
	const redraw = (): void => setFrame((count) => count + 1);

	if (last.current.key !== shown.key) {
		const before = last.current;
		const route = match(routes, before.path);
		const stacked = selectedTab.stack;
		const removed = !current.tabs.some((tab) => tab.stack.some((item) => item.key === before.key));
		// 復元でタブの並びが変わることがある。先頭の replace で名前だけ変わる場合も除く。
		const switched = tab.current !== selectedTab.name && (!removed || motions.has(shown.key));
		// 指で戻した画面は、すでに外へ出ているので動かさない。
		const swiped = drag.current?.key === before.key && drag.current.phase === "done";
		// 表示したことがある画面に移り、直前の画面が消えたときだけ「戻る」と扱う。
		const isBack = valid && removed && motions.has(shown.key);
		const isPush = !removed && !motions.has(shown.key)
			&& stacked[stacked.length - 2]?.key === before.key;

		moving.current = null;
		system.current = undefined;

		// OS の移り変わりは、タブを Router が持たないときだけ使う。外のタブバーまで動かさない。
		if (current.tabs.length === 1 && !switched) {
			const area = { width: width.current, height: height.current };

			if (isPush) {
				system.current = systemMove(shown, required(routes, shown.path), props, false, area);
			} else if (isBack && route && !swiped) {
				system.current = systemMove(before, route, props, true, area);
			}
		}

		if (switched) {
			// 前のタブで見ていた一枚だけを残す。画面を積む動きや戻る動きとは重ねない。
			if (valid && route && tabMotion && !swiped) {
				moving.current = { kind: "tab", entry: before };
			}

			motions.set(shown.key, "");
		} else if (system.current) {
			motions.set(shown.key, "");
		} else if (isBack && route && !swiped && exitTime(before, route, props) > 0) {
			moving.current = { kind: "pop", entry: before };
		} else if (isPush && exitTime(shown, required(routes, shown.path), props) > 0) {
			moving.current = { kind: "push", entry: before };
		}

		if (swiped || moving.current?.kind === "pop"
			|| (isBack && route && motionOf(route, props).name === "none")) {
			motions.set(shown.key, "");
		}

		drag.current = null;
		last.current = shown;
	}

	tab.current = selectedTab.name;

	// 途中で動きを減らしたときや、切り替え先で戻る操作を始めたときは退場を打ち切る。
	if (moving.current?.kind === "tab" && (!tabMotion || drag.current)) {
		moving.current = null;
	}

	const transition = moving.current;
	const movingRoute = transition ? match(routes, transition.entry.path) : undefined;
	const tabExit = transition?.kind === "tab";
	const leaving = transition && transition.kind !== "push" && movingRoute ? transition.entry : null;

	// 追加では新しい画面、戻るときとタブの切り替えでは前の画面の動きの終わりを待つ。
	const ending = leaving ?? shown;
	const endingRoute = transition?.kind === "push" ? match(routes, shown.path) : movingRoute;
	const arrival = useMotionEnd(
		endingRoute ? transition : null,
		endingRoute && !tabExit ? exitTime(ending, endingRoute, props) : 0,
		() => {
			if (!transition || moving.current !== transition) {
				return;
			}

			// 動き終えた指定は外す。残すと、隠して表示し直すたびに動きがやり直される。
			if (transition.kind === "push") {
				motions.set(shown.key, "");
			}

			moving.current = null;
			redraw();
		},
		tabExit ? EXIT_LIMIT : SCREEN_LIMIT,
	);

	const stacked = selectedTab.stack;
	const previous = stacked[stacked.length - 2];
	const dragging = drag.current?.key === shown.key ? drag.current : null;
	const sign = localeDirection(systemLocale() ?? "en") === "rtl" ? -1 : 1;
	const swipeable = !!previous && !shown.modal && (required(routes, shown.path).definition.gestureEnabled
		?? props.gestureEnabled ?? Platform.os === "ios");
	const under = dragging ? previous : transition?.kind === "push" ? transition.entry : undefined;

	if (under) {
		// 下に見せる間は、現れる動きをやり直さない。
		motions.set(under.key, "");
	}

	// 指の通知は後から届くので、最新の表示の状態を ref に置く。
	const gesture = useRef({ swipeable, key: shown.key, sign });

	useLayoutEffect(() => {
		gesture.current = { swipeable, key: shown.key, sign };
	}, [swipeable, shown.key, sign]);

	// 指を離した画面だけが終了を待つ。画面の変更と Router の破棄で予約を取り消す。
	const settling = dragging && dragging.phase !== "drag" ? dragging : null;
	/** 終了の通知と時間切れが重なっても、戻る操作を二度頼まない。 */
	const settled = useRef<Drag | null>(null);
	const finishDrag = (): void => {
		if (!settling || settled.current === settling || active.value !== owner
			|| drag.current !== settling || top(owner.nav.value).key !== settling.key) {
			return;
		}

		settled.current = settling;

		// ブラウザで履歴の移動が保留になっても、別の画面を戻さない。
		if (settling.phase === "done" && goBack(owner, (nav) =>
			active.value === owner && top(nav).key === settling.key ? 1 : 0)) {
			return;
		}

		drag.current = null;
		redraw();
	};
	const landed = useMotionEnd(settling, SETTLE, finishDrag, SCREEN_LIMIT);
	// 画面の中の長い動きを待たずに、画面そのものが移り終えた時点でも完了する。
	const landing = landed.onMotionEnd ? {
		...landed,
		onTransitionEnd: (event: TransitionEvent) => {
			if (event.propertyName === "transform") {
				finishDrag();
			}
		},
	} : landed;

	const [responder] = useState(() => {
		/** 指を離した位置から、戻るか元に戻すかを決める。 */
		function settle(phase: "done" | "cancel"): void {
			const active = drag.current;

			if (!active || active.phase !== "drag") {
				return;
			}

			drag.current = { ...active, phase };
			redraw();
		}

		return PanResponder.create({
			onMoveShouldSetPanResponderCapture(event, state) {
				const { swipeable: enabled, sign: direction } = gesture.current;
				const start = state.moveX - state.dx;
				const edge = direction > 0 ? start : getViewport().width - start;

				return enabled && event.pointerType !== "mouse" && edge <= EDGE
					&& state.dx * direction > 8 && Math.abs(state.dx) > Math.abs(state.dy);
			},
			onPanResponderGrant() {
				drag.current = { key: gesture.current.key, dx: 0, phase: "drag" };
				redraw();
			},
			onPanResponderMove(_event, state) {
				if (drag.current?.phase === "drag") {
					drag.current = { ...drag.current, dx: Math.max(0, state.dx * gesture.current.sign) };
					redraw();
				}
			},
			onPanResponderRelease(_event, state) {
				const { sign: direction } = gesture.current;
				const far = (drag.current?.dx ?? 0) > width.current / 2;

				settle(far || state.vx * direction > 0.3 ? "done" : "cancel");
			},
			onPanResponderTerminate: () => settle("cancel"),
			onPanResponderTerminationRequest: () => false,
		});
	});

	const alive = new Set(current.tabs.flatMap((tab) => tab.stack.map((item) => item.key)));

	// 退場中の画面だけは、動きが終わるまで中身と動きの指定を両方残す。
	for (const key of motions.keys()) {
		if (!alive.has(key) && key !== leaving?.key) {
			motions.delete(key);
			contents.delete(key);
		}
	}

	const children = current.tabs.flatMap((tab) => tab.stack.map((item, index) => {
		const route = required(routes, item.path);

		// 履歴に残る画面は同じ位置と key で動かし、子の状態とスクロール位置を保つ。
		if (tabExit && item.key === leaving?.key) {
			return screen(
				item, route, false, false, props,
				content(contents, item.key, route, false, index), "", "tab", arrival,
			);
		}

		const { name } = motionOf(route, props);
		const reveal = name === "none" ? "" : "ruvo-screen-reveal";

		let motion = motions.get(item.key);

		if (motion === undefined) {
			const pushed = tab.stack.length > 1;

			motion = isFirst ? "" : pushed ? enterClass(name) : reveal;
		} else if (item !== shown && item.key !== under?.key) {
			// 一度隠れた画面が再び現れるときは、戻る動きにする。移り変わりの下に残る画面は、
			// 見えたままなので動かさない。
			motion = reveal;
		}

		motions.set(item.key, motion);

		const moved = under !== undefined && (item === shown || item.key === under.key);
		const role: Role = !moved ? "" : item === shown ? "top" : "under";
		// `push-*` は、前の画面も反対側へ動かす。
		let mover: Motion | undefined;
		let companion = "";

		if (!dragging && role === "under") {
			mover = motionOf(required(routes, shown.path), props);
			companion = companionClass(mover.name, "pushed");
		} else if (item === shown && leaving && !tabExit && movingRoute) {
			mover = motionOf(movingRoute, props);
			companion = companionClass(mover.name, "returned");
		}

		const wait = item !== shown ? undefined
			: settling ? landing : transition?.kind === "push" ? arrival : undefined;

		return screen(
			item, route, item === shown, tab.stack.length > 1, props,
			content(contents, item.key, route, item === shown, index), companion || motion, role,
			wait, dragging, width.current, sign, system.current, companion ? mover : undefined,
		);
	}));

	if (leaving && movingRoute && !alive.has(leaving.key)) {
		// 戻る操作で履歴から消えた画面。ブラウザでタブごと戻る場合も一度だけ描く。
		const motion = tabExit ? "" : enterClass(motionOf(movingRoute, props).name);

		const index = contents.get(leaving.key)?.index ?? 1;

		children.push(screen(
			leaving, movingRoute, false, false, props,
			content(contents, leaving.key, movingRoute, false, index), motion,
			tabExit ? "tab" : "leaving", arrival,
		));
	}

	return jsx("view", {
		className: props.className ?? "ruvo-router",
		...(swipeable ? responder.panHandlers : {}),
		onLayout: (event: { nativeEvent: { layout: { width: number; height: number } } }) => {
			width.current = event.nativeEvent.layout.width;
			height.current = event.nativeEvent.layout.height;
		},
		style: {
			width: "100%",
			height: "100%",
			// 画面を重ねて動かす間だけ、はみ出しを隠して重ねる基準にする。
			position: leaving || under ? "relative" : undefined,
			overflow: leaving || under ? "hidden" : undefined,
		},
		children,
	});
}
