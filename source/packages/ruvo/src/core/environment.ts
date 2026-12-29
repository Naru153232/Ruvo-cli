// 実行環境、端末の配色、画面下のキーボードを読み取る。
import { getViewport, onAppEvent } from "ruvo/app";
import { runtime } from "ruvo/runtime";
import { host } from "ruvo/operation";

export type SystemColorScheme = "light" | "dark";
export type PlatformName =
	| "macos" | "ios" | "android" | "windows" | "linux" | "web" | "headless" | "unknown";

/** 画面の変化から指定された値だけを取り出し、変わったときに通知する。 */
function watch<T>(get: () => T, listener: (value: T) => void): () => void {
	let value = get();

	return onAppEvent("viewport", () => {
		const next = get();

		if (!Object.is(value, next)) {
			value = next;
			listener(next);
		}
	});
}

/** 実行中の OS。enum と同じく `OS.MacOS` の形で使い、型も `OS` で書ける。 */
export const OS = {
	MacOS: "macos",
	IOS: "ios",
	Android: "android",
	Windows: "windows",
	Linux: "linux",
	Web: "web",
	Headless: "headless",
	Unknown: "unknown",
} as const;
export type OS = (typeof OS)[keyof typeof OS];

/** `Platform.select` に渡す値。OS ごと、`mobile` / `desktop` ごと、残りの順に選ぶ。 */
export type PlatformChoices<T> = Partial<Record<OS | "mobile" | "desktop", T>> & {
	default?: T;
};

export const Platform = {
	/** 実行中の OS。iPadOS は `OS.IOS` になる。 */
	get os(): OS {
		return Platform.name as OS;
	},
	/** iOS か Android で動作しているか。 */
	get isMobile(): boolean {
		return Platform.os === OS.IOS || Platform.os === OS.Android;
	},
	/** macOS、Windows、Linux のアプリとして動作しているか。 */
	get isDesktop(): boolean {
		const os = Platform.os;

		return os === OS.MacOS || os === OS.Windows || os === OS.Linux;
	},
	/** 実行中の OS に合う値を選ぶ。合う指定も `default` もなければ undefined。 */
	select<T>(choices: PlatformChoices<T>): T | undefined {
		const os = Platform.os;

		if (os in choices) {
			return choices[os];
		}

		if (Platform.isMobile && "mobile" in choices) {
			return choices.mobile;
		}

		if (Platform.isDesktop && "desktop" in choices) {
			return choices.desktop;
		}

		return choices.default;
	},
	/** 実行中のホストの種類。個人や端末を識別する値は返さない。 */
	get name(): PlatformName {
		const name = host()?.hostInfo?.name;

		switch (name) {
			case "macos":
			case "ios":
			case "android":
			case "windows":
			case "linux":
			case "web":
			case "headless":
				return name;
			default:
				return "unknown";
		}
	},
	/** 指定したホストで動作しているかを調べる。 */
	is(name: PlatformName): boolean {
		return Platform.name === name;
	},
};

export const SystemTheme = {
	/** 現在の配色。ホストが提供していなければ明るい配色を返す。 */
	get current(): SystemColorScheme {
		return getViewport().colorScheme ?? "light";
	},
	/** 配色の変更を購読し、解除する関数を返す。 */
	subscribe(listener: (scheme: SystemColorScheme) => void): () => void {
		return watch(() => SystemTheme.current, listener);
	},
};

export const Keyboard = {
	/** 画面下を覆うソフトウェアキーボードの論理ピクセル数。 */
	get height(): number {
		return getViewport().keyboardHeight;
	},
	/** ソフトウェアキーボードによる画面下端の重なりがあるかを調べる。 */
	get visible(): boolean {
		return Keyboard.height > 0;
	},
	/** 重なりの高さが変化したときだけ通知し、解除する関数を返す。 */
	subscribe(listener: (height: number) => void): () => void {
		return watch(() => Keyboard.height, listener);
	},
};

export type AppStatus = "active" | "background";

export const AppState = {
	/** アプリが手前にあるか、背景にあるか。 */
	get current(): AppStatus {
		return runtime.background ? "background" : "active";
	},
	/** 手前と背景の切り替えを購読し、解除する関数を返す。 */
	subscribe(listener: (status: AppStatus) => void): () => void {
		const pause = onAppEvent("pause", () => listener("background"));
		const resume = onAppEvent("resume", () => listener("active"));

		return () => {
			pause();
			resume();
		};
	},
};
