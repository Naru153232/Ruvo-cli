// ステータスバー、画面の向き、自動消灯の設定。複数の画面が同時に指定しても混ざらないようにする。
import { DeviceError, host } from "ruvo/operation";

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

/** 解除されていない指定。後のものを優先する。 */
const requests: ScreenOptions[] = [];
let sent = DEFAULTS;

/** 有効な指定を項目ごとに重ね、変わったときだけホストに渡す。 */
function update(): void {
	const next = { ...DEFAULTS };

	for (const request of requests) {
		next.statusBarHidden = request.statusBarHidden ?? next.statusBarHidden;
		next.statusBarContent = request.statusBarContent ?? next.statusBarContent;
		next.orientation = request.orientation ?? next.orientation;
		next.keepAwake = request.keepAwake ?? next.keepAwake;
	}

	const isSame =
		next.statusBarHidden === sent.statusBarHidden
		&& next.statusBarContent === sent.statusBarContent
		&& next.orientation === sent.orientation
		&& next.keepAwake === sent.keepAwake;

	if (isSame) {
		return;
	}

	sent = next;
	host()?.commit([["screen", 0, next]]);
}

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
		const request = validated(options);

		requests.push(request);
		update();

		return () => {
			const index = requests.indexOf(request);

			if (index >= 0) {
				requests.splice(index, 1);
				update();
			}
		};
	},
};

/** 開発時の再読み込みで前のコードが捨てられるとき、画面の設定も初めに戻す。 */
function cleanup(): void {
	requests.length = 0;
	update();
}
host()?.onDispose?.(cleanup);
