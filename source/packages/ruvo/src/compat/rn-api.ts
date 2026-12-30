// ruvo/rn-api。React Native の画面以外の API のうち、Ruvo の機能で同じ意味にできるもの。
import { getViewport, onAppEvent, useViewport } from "ruvo/app";
import { AppState as RuvoAppState, Keyboard as RuvoKeyboard, Platform as RuvoPlatform, SystemTheme } from "ruvo/environment";
import { batch } from "ruvo/runtime";
import { isRightToLeft } from "ruvo/rn-style";

type Subscription = { remove(): void };

/** 解除の関数を、React Native の購読の形にする。 */
function subscription(remove: () => void): Subscription {
	return { remove };
}

export const Platform = {
	/** 実行中の OS。React Native と同じ文字列。 */
	get OS(): string {
		return RuvoPlatform.os;
	},
	/** OS の名前、`native`(Web 以外)、`default` の順に選ぶ。 */
	select<T>(choices: Record<string, T>): T | undefined {
		const os = RuvoPlatform.os;

		if (os in choices) {
			return choices[os];
		}

		if (os !== "web" && "native" in choices) {
			return choices.native;
		}

		return choices.default;
	},
	isTV: false,
	isTesting: false,
};

/** 画面の大きさ。ウィンドウと画面は区別しない。 */
function measure() {
	const { width, height, scale, fontScale = 1 } = getViewport();

	return { width, height, scale, fontScale };
}

export const Dimensions = {
	get(_dimension: "window" | "screen") {
		return measure();
	},
	addEventListener(
		_type: "change",
		listener: (event: { window: ReturnType<typeof measure>; screen: ReturnType<typeof measure> }) => void,
	): Subscription {
		let last = measure();

		return subscription(onAppEvent("viewport", () => {
			const next = measure();

			if (next.width !== last.width || next.height !== last.height || next.fontScale !== last.fontScale) {
				last = next;
				listener({ window: next, screen: next });
			}
		}));
	},
};

/** 画面の大きさ。変わったら描き直す。 */
export function useWindowDimensions() {
	const { width, height, scale, fontScale = 1 } = useViewport();

	return { width, height, scale, fontScale };
}

export const PixelRatio = {
	get(): number {
		return getViewport().scale;
	},
	getFontScale(): number {
		return getViewport().fontScale ?? 1;
	},
	getPixelSizeForLayoutSize(size: number): number {
		return Math.round(size * PixelRatio.get());
	},
	roundToNearestPixel(size: number): number {
		return Math.round(size * PixelRatio.get()) / PixelRatio.get();
	},
};

export const Appearance = {
	getColorScheme() {
		return SystemTheme.current;
	},
	addChangeListener(listener: (preferences: { colorScheme: "light" | "dark" }) => void): Subscription {
		return subscription(SystemTheme.subscribe((colorScheme) => listener({ colorScheme })));
	},
};

/** OS の配色。変わったら描き直す。 */
export function useColorScheme(): "light" | "dark" {
	return useViewport().colorScheme ?? "light";
}

export const AppState = {
	get currentState() {
		return RuvoAppState.current;
	},
	addEventListener(_type: "change", listener: (status: "active" | "background") => void): Subscription {
		return subscription(RuvoAppState.subscribe(listener));
	},
};

/** フォーカスのある `TextInput` を閉じる関数。`Keyboard.dismiss` が呼ぶ。 */
export const focused: { blur: (() => void) | null } = { blur: null };

export const Keyboard = {
	/** `Will` と `Did` は同じ時点で呼ぶ。 */
	addListener(type: string, listener: (event: any) => void): Subscription {
		const shows = type.endsWith("Show");
		let visible = RuvoKeyboard.visible;

		return subscription(RuvoKeyboard.subscribe((height) => {
			const next = height > 0;

			if (next !== visible) {
				visible = next;

				if (next === shows) {
					const { width, height: screen } = getViewport();

					listener({ endCoordinates: { width, height, screenX: 0, screenY: screen - height } });
				}
			}
		}));
	},
	/** Ruvo の `TextInput` のフォーカスを外して、キーボードを閉じる。 */
	dismiss(): void {
		focused.blur?.();
	},
	isVisible(): boolean {
		return RuvoKeyboard.visible;
	},
};

export const I18nManager = {
	get isRTL(): boolean {
		return isRightToLeft();
	},
	getConstants() {
		return { isRTL: isRightToLeft(), doLeftAndRightSwapInRTL: false };
	},
};

export const InteractionManager = {
	/** 今の処理が終わってから実行する。 */
	runAfterInteractions(task?: (() => unknown) | { gen: () => Promise<unknown> }) {
		let timer: ReturnType<typeof setTimeout> | undefined;
		const done = new Promise<unknown>((resolve, reject) => {
			timer = setTimeout(() => {
				try {
					resolve(typeof task === "function" ? task() : task?.gen());
				} catch (error) {
					reject(error);
				}
			}, 0);
		});

		return {
			then: done.then.bind(done),
			done: done.then.bind(done),
			cancel: () => clearTimeout(timer as number | undefined),
		};
	},
};

/** 開発中の警告の表示はないので、何もしない。 */
export const LogBox = {
	ignoreLogs(_patterns: readonly unknown[]): void {},
	ignoreAllLogs(_ignore?: boolean): void {},
};

/** ネイティブのモジュールはない。部品はこれを見て、代わりの処理を選ぶ。 */
export const NativeModules: Record<string, any> = {};

export const TurboModuleRegistry = {
	get(_name: string): null {
		return null;
	},
};

/** 中の状態の変更を、一度の描き直しにまとめる。 */
export function unstable_batchedUpdates<T>(update: (value: T) => void, value?: T): void {
	batch(() => update(value as T));
}
