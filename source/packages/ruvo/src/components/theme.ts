// ruvo/theme。明るい配色と暗い配色の値をまとめ、端末の設定かアプリの指定で切り替える。
import { useViewport } from "ruvo/app";
import { state } from "ruvo/state";

export type ThemeMode = "system" | "light" | "dark";

export type Theme<T> = {
	/** アプリの指定。`system` は端末の設定に従う。 */
	readonly mode: ThemeMode;
	setMode(mode: ThemeMode): void;
	/** 使う配色の値。コンポーネントの中で、毎回同じ順序で呼ぶ。 */
	use(): T;
};

/** 配色を作る。ファイルの直下で一度だけ呼ぶ。 */
export function createTheme<T>(
	options: { light: T; dark: T; mode?: ThemeMode },
): Theme<T> {
	const mode = state<ThemeMode>(options.mode ?? "system");

	return {
		get mode() {
			return mode.value;
		},
		setMode(next) {
			mode.value = next;
		},
		use() {
			const viewport = useViewport();
			const chosen = mode.value === "system" ? (viewport.colorScheme ?? "light") : mode.value;

			return chosen === "dark" ? options.dark : options.light;
		},
	};
}
