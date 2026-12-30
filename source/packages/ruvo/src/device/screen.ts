// ステータスバー、画面の向き、自動消灯の設定。複数の画面が同時に指定しても混ざらないようにする。
import { DeviceError, host } from "ruvo/operation";
import { settings } from "ruvo/settings";

/** ステータスバーの文字の色。`auto` は OS の配色に合わせる。 */
export type StatusBarContent = "auto" | "light" | "dark";
/** 画面の向き。`auto` は端末の向きと OS の設定に従う。 */
export type ScreenOrientation = "auto" | "portrait" | "landscape";

export type ScreenOptions = {
	statusBarHidden?: boolean;
	statusBarContent?: StatusBarContent;
	orientation?: ScreenOrientation;
	/** 操作がなくても画面を消さない。電池を使うので、必要な間だけ指定する。 */
	keepAwake?: boolean;
};

type Settings = Required<ScreenOptions>;

const DEFAULTS: Settings = {
	statusBarHidden: false,
	statusBarContent: "auto",
	orientation: "auto",
	keepAwake: false,
};
const CONTENTS: readonly unknown[] = ["auto", "light", "dark"];
const ORIENTATIONS: readonly unknown[] = ["auto", "portrait", "landscape"];

const register = settings("screen", DEFAULTS);

/** 型を通らない値を拒否し、後で書き換えられても変わらないように写す。 */
function validated(options: ScreenOptions): ScreenOptions {
	const { statusBarHidden, statusBarContent, orientation, keepAwake } = options;
	const isValid =
		(statusBarHidden === undefined || typeof statusBarHidden === "boolean")
		&& (statusBarContent === undefined || CONTENTS.includes(statusBarContent))
		&& (orientation === undefined || ORIENTATIONS.includes(orientation))
		&& (keepAwake === undefined || typeof keepAwake === "boolean");

	if (!isValid) {
		throw new DeviceError("invalid");
	}

	return { statusBarHidden, statusBarContent, orientation, keepAwake };
}

export const Screen = {
	/** ホストがその項目を変えられるか。対応しない項目の指定は無視される。 */
	supports(name: keyof ScreenOptions): boolean {
		const support = host()?.hostInfo?.screen;

		switch (name) {
			case "statusBarHidden":
			case "statusBarContent":
				return !!support?.statusBar;
			case "orientation":
				return !!support?.orientation;
			case "keepAwake":
				return !!support?.keepAwake;
			default:
				return false;
		}
	},
	/**
	 * 設定を重ね、取り消す関数を返す。省略した項目は、先の指定か既定値のままにする。
	 * `useEffect` から返せば、その部品を表示している間だけ有効になる。
	 */
	apply(options: ScreenOptions): () => void {
		return register(validated(options));
	},
};
