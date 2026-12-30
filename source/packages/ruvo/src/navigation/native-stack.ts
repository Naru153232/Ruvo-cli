// `createNativeStackNavigator`。React Navigation の native-stack と同じ書き方で、画面を一か所にまとめる。
// 履歴、戻る操作、画面の動きは `Router` が受け持ち、ここでは名前と引数の変換と見出しを作る。
import { message } from "ruvo/messages";
import { styleText } from "ruvo/props";
import { Fragment, jsx, withParts } from "ruvo/jsx-runtime";
import type { Child, Component, Parts, Style, VNode } from "ruvo/jsx-runtime";
import { Router, router, Screen as RouterScreen } from "ruvo/router";
import { definitions, formatPath, match } from "ruvo/routes";
import type { Definition, Path, Route, ScreenAnimation } from "ruvo/routes";
import { createContext, useContext, useMemo, useState } from "ruvo/state";
import type { NavigationSnapshot } from "ruvo/navigation";

export { screenAnimation } from "ruvo/routes";
export type { ScreenAnimation, ScreenAnimationSpec, ScreenKeyframes } from "ruvo/routes";

/** 画面の名前と、その引数の型の一覧。 */
export type ParamList = Record<string, object | undefined>;

export type NativeStackOptions = {
	/** 見出しの文字。省略すると画面の名前。 */
	title?: string;
	/** 見出しの中央に置くもの。`title` より優先する。 */
	headerTitle?: string | (() => Child);
	/** `false` で見出しを隠す。 */
	headerShown?: boolean;
	headerLeft?: () => Child;
	headerRight?: () => Child;
	/** `false` で戻るボタンを出さない。 */
	headerBackVisible?: boolean;
	/** 戻るボタンに添える文字。 */
	headerBackTitle?: string;
	/** 戻るボタンと見出しの色。 */
	headerTintColor?: string;
	headerStyle?: Style;
	headerTitleStyle?: Style;
	/** 見出しの下の内容のスタイル。 */
	contentStyle?: Style;
	/** `modal` は下から重ねて開く。 */
	presentation?: "card" | "modal";
	animation?: ScreenAnimation;
	/** 画面の出入りにかける時間(ミリ秒)。 */
	animationDuration?: number;
	/** 端から指を動かして戻れるか。省略すると iOS だけ戻れる。 */
	gestureEnabled?: boolean;
};

/** 引数が要らない画面は、名前だけで開ける。 */
type Arguments<L, N extends keyof L> = undefined extends L[N]
	? [name: N, params?: L[N]] : [name: N, params: L[N]];

export type NativeStackNavigation<L = any> = {
	/** その画面へ移る。表示中の画面の名前を指定すると、引数を入れ替える。 */
	navigate<N extends keyof L & string>(...args: Arguments<L, N>): void;
	/** 同じ名前でも、画面を積む。 */
	push<N extends keyof L & string>(...args: Arguments<L, N>): void;
	/** 表示中の画面を入れ替える。 */
	replace<N extends keyof L & string>(...args: Arguments<L, N>): void;
	goBack(): boolean;
	canGoBack(): boolean;
	popToTop(): boolean;
	/** 今の画面の見出しなどを変える。描画中ではなく、`useEffect` や操作の中で呼ぶ。 */
	setOptions(options: NativeStackOptions): void;
};

export type NativeStackRoute<P = any> = {
	readonly key: string;
	readonly name: string;
	readonly params: Readonly<P>;
};

export type NativeStackScreenProps<L = any, N extends keyof L = keyof L> = {
	navigation: NativeStackNavigation<L>;
	route: NativeStackRoute<L[N]>;
};

type OptionsInput = NativeStackOptions
	| ((props: { navigation: NativeStackNavigation; route: NativeStackRoute }) => NativeStackOptions);

export type NativeStackScreenDefinition<L = any, N extends keyof L = keyof L> = {
	name: N & string;
	component: Component<NativeStackScreenProps<L, N>>;
	options?: OptionsInput;
	/** 引数を指定せずに開いた時の値。指定した引数が優先する。 */
	initialParams?: Partial<L[N]>;
	/** URL とリンクで使うパス。`/books/:id` の `:id` は引数から入る。省略すると画面の名前。 */
	path?: Path;
};

export type NativeStackNavigatorProps<L = any> = Parts<"header" | "title" | "back" | "chevron" | "content"> & {
	children: Child;
	/** 最初の画面。省略すると最初に並べた画面。 */
	initialRouteName?: keyof L & string;
	/** すべての画面の指定。画面ごとの `options` が優先する。 */
	screenOptions?: OptionsInput;
	history?: boolean;
	linkPrefixes?: readonly string[];
	onStateChange?: (state: NavigationSnapshot) => void;
	className?: string;
};

type Spec = { definition: NativeStackScreenDefinition; path: Path };
type Stack = {
	specs: Map<string, Spec>;
	routes: Definition[];
	screenOptions?: OptionsInput;
};

/** 表示中の Navigator。画面の外の部品からも移動できるようにする。 */
let mounted: Stack | undefined;

const StackContext = createContext<Stack | undefined>(undefined);
const ScreenContext = createContext<
	{ navigation: NativeStackNavigation; route: NativeStackRoute } | undefined
>(undefined);

/** 名前と引数から、`Router` のパスを作る。パスに入らない引数はクエリに JSON で入れる。 */
function pathOf(name: string, params?: object): Path {
	const spec = mounted?.specs.get(name);

	if (!spec) {
		throw new RangeError(message("router.unknown"));
	}

	const rest: Record<string, unknown> = { ...spec.definition.initialParams, ...params };
	const segments: Record<string, string> = {};

	for (const part of spec.path.split("/")) {
		if (part.startsWith(":")) {
			const key = part.slice(1);

			if (rest[key] !== undefined) {
				segments[key] = String(rest[key]);
				delete rest[key];
			}
		}
	}

	const base = formatPath(spec.path, spec.path.includes("/:") ? segments : undefined);
	const query = Object.values(rest).some((value) => value !== undefined)
		? `?p=${encodeURIComponent(JSON.stringify(rest))}` : "";

	return `${base}${query}` as Path;
}

/** パスとクエリから、画面に渡す引数を戻す。外から来た値なので、壊れた JSON は使わない。 */
function paramsOf(spec: Spec, route: Route): object {
	let extra: object = {};

	try {
		const value: unknown = JSON.parse(route.query.p ?? "{}");

		if (value && typeof value === "object" && !Array.isArray(value)) {
			extra = value;
		}
	} catch {
		// リンクの引数が読めなくても、画面は開く。
	}

	return { ...spec.definition.initialParams, ...extra, ...route.params };
}

/** 表示中の画面の名前。 */
function currentName(): string | undefined {
	const stack = mounted;
	const path = router.current;
	const found = stack && path ? match(stack.routes, path) : undefined;

	return [...(stack?.specs ?? [])].find(([, spec]) => spec.path === found?.definition.pattern)?.[0];
}

/** `presentation` が `modal` の画面は、下から重ねて開く。 */
function open(name: string, params?: object): void {
	const spec = mounted?.specs.get(name);
	const options = spec?.definition.options;
	const modal = typeof options === "object" && options.presentation === "modal";
	const path = pathOf(name, params);

	router[modal ? "present" : "push"](path);
}

/** 画面の外からも使える操作。`setOptions` は画面の中でだけ効く。 */
export const navigation: NativeStackNavigation = {
	navigate(name: string, params?: object): void {
		if (currentName() !== name) {
			open(name, params);
		} else if (params) {
			router.replace(pathOf(name, params));
		}
	},
	push(name: string, params?: object): void {
		open(name, params);
	},
	replace(name: string, params?: object): void {
		router.replace(pathOf(name, params));
	},
	goBack: () => router.back(),
	canGoBack: () => router.canGoBack,
	popToTop: () => router.popToTop(),
	setOptions: () => {},
} as NativeStackNavigation;

/** 画面の中では `setOptions` も使える操作を、外では `navigation` を返す。 */
export function useNavigation<L = any>(): NativeStackNavigation<L> {
	return (useContext(ScreenContext)?.navigation ?? navigation) as NativeStackNavigation<L>;
}

/** 表示している画面の名前と引数。画面の中で呼ぶ。 */
export function useRoute<P = any>(): NativeStackRoute<P> {
	const screen = useContext(ScreenContext);

	if (!screen) {
		throw new Error(message("router.none"));
	}

	return screen.route as NativeStackRoute<P>;
}

/** 見出しの色に、アプリの指定を重ねる。 */
function titleStyle(tint: string | undefined, given: Style | undefined): Style | undefined {
	if (!tint) {
		return given;
	}

	return given === undefined ? `color: ${tint}` : `color: ${tint}; ${styleText(given)}`;
}

/** 見出しを作る。 */
function header(name: string, options: NativeStackOptions, canGoBack: boolean): VNode {
	const tint = options.headerTintColor;
	const color = tint ? { color: tint } : undefined;
	const title = options.headerTitle ?? options.title ?? name;
	let left: Child = options.headerLeft?.();

	if (!options.headerLeft && canGoBack && options.headerBackVisible !== false) {
		left = jsx("button", {
			class: "ruvo-native-stack-back",
			"aria-label": options.headerBackTitle ?? message("stack.back"),
			style: color,
			onPress: () => router.back(),
			children: [
				jsx("text", { class: "ruvo-native-stack-chevron", "aria-hidden": true, children: "‹" }),
				options.headerBackTitle ? jsx("text", { children: options.headerBackTitle }) : null,
			],
		});
	}

	return jsx("view", {
		class: "ruvo-native-stack-header",
		style: options.headerStyle,
		children: [
			jsx("view", { class: "ruvo-native-stack-side", children: left }),
			jsx("view", {
				class: "ruvo-native-stack-center",
				children: typeof title === "function" ? title() : jsx("text", {
					class: "ruvo-native-stack-title",
					role: "heading",
					style: titleStyle(tint, options.headerTitleStyle),
					children: title,
				}),
			}),
			jsx("view", { class: "ruvo-native-stack-side ruvo-native-stack-right", children: options.headerRight?.() }),
		],
	});
}

/** 1 画面分。指定と `setOptions` の値を重ねて、見出しと内容を作る。 */
function StackScreen(props: { name: string; route: Route }): VNode {
	const stack = useContext(StackContext)!;
	const spec = stack.specs.get(props.name)!;
	const [changed, setChanged] = useState<NativeStackOptions>({});
	const [own] = useState<NativeStackNavigation>(() => ({
		...navigation,
		setOptions: (next) => setChanged((before) => ({ ...before, ...next })),
	}));
	const route: NativeStackRoute = {
		key: props.route.path, name: props.name, params: paramsOf(spec, props.route),
	};
	const read = (input?: OptionsInput): NativeStackOptions | undefined =>
		typeof input === "function" ? input({ navigation: own, route }) : input;
	const options: NativeStackOptions = {
		...read(stack.screenOptions), ...read(spec.definition.options), ...changed,
	};
	const component = spec.definition.component as Component<NativeStackScreenProps>;
	// パスが同じ間は同じ要素を使い、手前に画面を重ねたり戻ったりしても作り直さない。
	const body = useMemo(() => jsx(component, { navigation: own, route }), [route.key, component]);

	const value = useMemo(() => ({ navigation: own, route }), [route.key]);

	return jsx(ScreenContext.Provider, {
		value,
		children: jsx("view", {
			class: "ruvo-native-stack",
			children: [
				options.headerShown === false
					? null : header(props.name, options, props.route.canGoBack),
				jsx("view", {
					class: "ruvo-native-stack-content",
					style: options.contentStyle,
					children: body,
				}),
			],
		}),
	});
}

/** 子の `Screen` を、並べた順に読み取る。 */
function collect(children: Child, screen: unknown): NativeStackScreenDefinition[] {
	if (children == null || typeof children === "boolean") {
		return [];
	}

	if (Array.isArray(children)) {
		return children.flatMap((child) => collect(child, screen));
	}

	const node = children as VNode;

	if (node.type === Fragment) {
		return collect(node.props.children as Child, screen);
	}

	if (node.type !== screen) {
		throw new TypeError(message("routes.child"));
	}

	return [node.props as NativeStackScreenDefinition];
}

/** `Navigator` と `Screen` の組を作る。ファイルの直下で呼ぶ。 */
export function createNativeStackNavigator<L = any>() {
	/** `Navigator` の直下で、名前と画面の部品を結び付ける。 */
	function Screen<N extends keyof L & string>(_props: NativeStackScreenDefinition<L, N>): never {
		throw new Error(message("routes.outside"));
	}

	// 画面ごとの部品は、描き直しても同じものを使う。別のものにすると、画面の state が消える。
	const components = new Map<string, Component<Route>>();

	/** 名前ごとの、`Router` に登録する部品。 */
	function componentOf(name: string): Component<Route> {
		let component = components.get(name);

		if (!component) {
			component = (route) => jsx(StackScreen, { name, route });
			components.set(name, component);
		}

		return component;
	}

	/** 画面をまとめて表示する。アプリの一番上に 1 つ置く。 */
	function Navigator(props: NativeStackNavigatorProps<L>): VNode {
		const list = collect(props.children, Screen);
		const first = props.initialRouteName ?? list[0]?.name;
		const specs = new Map<string, Spec>(list.map((definition) => {
			const path = definition.path
				?? (definition.name === first ? "/" : `/${encodeURIComponent(definition.name)}` as Path);

			return [definition.name, { definition, path }];
		}));
		const shared = typeof props.screenOptions === "object" ? props.screenOptions : {};
		const screens = list.map((definition) => {
			const options = {
				...shared, ...(typeof definition.options === "object" ? definition.options : {}),
			};

			return jsx(RouterScreen as unknown as Component<Record<string, unknown>>, {
				path: specs.get(definition.name)!.path,
				component: componentOf(definition.name),
				animation: options.animation,
				animationDuration: options.animationDuration,
				gestureEnabled: options.gestureEnabled,
			}, definition.name);
		});
		const stack: Stack = { specs, routes: definitions(screens), screenOptions: props.screenOptions };

		// 画面の部品が最初の描画や effect から移動できるよう、描く間に知らせる。
		mounted = stack;

		return jsx(StackContext.Provider, {
			value: stack,
			children: jsx(Router, {
				history: props.history,
				linkPrefixes: props.linkPrefixes,
				onChange: props.onStateChange,
				className: props.className,
				initialPath: first ? pathOf(first) : undefined,
				children: screens,
			}),
		});
	}

	withParts(Navigator, {
		header: "ruvo-native-stack-header",
		title: "ruvo-native-stack-title",
		back: "ruvo-native-stack-back",
		chevron: "ruvo-native-stack-chevron",
		content: "ruvo-native-stack-content",
	});

	return { Navigator, Screen };
}
