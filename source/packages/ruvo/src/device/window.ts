// デスクトップのウィンドウの題名、大きさ、全画面。複数の画面が同時に指定しても混ざらないようにする。
import { byteLength, DeviceError, host } from "ruvo/operation";
import { settings } from "ruvo/settings";

export type WindowOptions = {
	/** 題名。省略するとアプリの名前になる。 */
	title?: string;
	/** 中身の大きさ。`width` と `height` は一緒に指定する。 */
	width?: number;
	height?: number;
	fullscreen?: boolean;
};

type Settings = { title: string | null; width: number | null; height: number | null; fullscreen: boolean };

const DEFAULTS: Settings = { title: null, width: null, height: null, fullscreen: false };
const MAX_TITLE = 256;
const MAX_SIDE = 16384;

const register = settings("window", DEFAULTS);

/** 一行で表示できる長さの題名か。 */
export function isTitle(title: unknown): title is string {
	return typeof title === "string" && title !== "" && !/\p{Cc}/u.test(title)
		&& byteLength(title, MAX_TITLE) <= MAX_TITLE;
}

/** 表示できる範囲の大きさか。 */
function isSide(side: unknown): boolean {
	return typeof side === "number" && side >= 1 && side <= MAX_SIDE;
}

/** 型を通らない値を拒否し、後で書き換えられても変わらないように写す。 */
function validated(options: WindowOptions): WindowOptions {
	const { title, width, height, fullscreen } = options;
	const hasSize = width !== undefined || height !== undefined;
	const isValid =
		(title === undefined || isTitle(title))
		&& (!hasSize || (isSide(width) && isSide(height)))
		&& (fullscreen === undefined || typeof fullscreen === "boolean");

	if (!isValid) {
		throw new DeviceError("invalid");
	}

	return { title, width, height, fullscreen };
}

export const Window = {
	/** ウィンドウを変えられるホストか。対応しない環境では指定を無視する。 */
	isAvailable(): boolean {
		return !!host()?.hostInfo?.window;
	},
	/**
	 * 設定を重ね、取り消す関数を返す。省略した項目は、先の指定か既定値のままにする。
	 * `useEffect` から返せば、その部品を表示している間だけ有効になる。
	 */
	apply(options: WindowOptions): () => void {
		return register(validated(options));
	},
};
