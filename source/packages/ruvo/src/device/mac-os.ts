// macOS だけの機能: ツールバー、メニューバーの項目、Dock、色と書体のパネル、印刷。
import { callNative, mapTask, nativeAvailable, onNativeEvent } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

/** メニューの項目。`"separator"` は区切り線になる。 */
export type MacMenuItem = { id: string; title: string } | "separator";

/** 画面上部のメニューバーに置く項目。`title` か `symbol` のどちらかは必ず指定する。 */
export type MenuBarItemOptions = {
	title?: string;
	/** SF Symbols の名前。 */
	symbol?: string;
	tooltip?: string;
	/** 押すと開くメニュー。省略すると、押したときにウィンドウを前に出す。 */
	items?: readonly MacMenuItem[];
};

type ToolbarBase = {
	id: string;
	/** 項目の名前。`labels` を指定すると、絵柄の下にも出る。 */
	label?: string;
	tooltip?: string;
	disabled?: boolean;
};

export type ToolbarButton = ToolbarBase & {
	type?: "button";
	/** SF Symbols の名前。省略すると、`label` をボタンの中に出す。 */
	symbol?: string;
};

/** 横に並べた選択肢から1つを選ぶ。 */
export type ToolbarSegments = ToolbarBase & {
	type: "segments";
	options: readonly string[];
	/** 選んでいる番号。 */
	selected?: number;
};

export type ToolbarSearch = ToolbarBase & { type: "search"; placeholder?: string };

/** `"space"` は決まった幅、`"flexibleSpace"` は余った幅を空ける。 */
export type ToolbarItem =
	| ToolbarButton | ToolbarSegments | ToolbarSearch | "space" | "flexibleSpace";

export type ToolbarOptions = {
	items: readonly ToolbarItem[];
	/** 絵柄の下に名前も出す。 */
	labels?: boolean;
};

/** 押した項目。`index` は、`segments` で選んだ番号。 */
export type ToolbarPress = { id: string; index: number | null };

/** 書体のパネルで選んだ書体。`name` は太さまで含む名前。 */
export type FontChoice = { family: string | null; name: string; size: number };

/** 戻り値のない手続きを呼ぶ。 */
function run(method: string, args?: unknown): DeviceTask<void> {
	return mapTask(callNative<null>("mac", method, args), () => undefined);
}

export const MacOS = {
	isAvailable: (): boolean => nativeAvailable("mac"),
	/** 利用者が選んだアクセントカラー。`#rrggbb`。 */
	accentColor: (): DeviceTask<string> => callNative("mac", "accentColor"),
	/** アクセントカラーの変化。先に `accentColor` を一度呼ぶ。 */
	onAccentColorChange: (listener: (color: string) => void): (() => void) =>
		onNativeEvent<string>("mac", "accentColor", listener),

	/** ウィンドウの上のツールバーを置き換える。`null` か空の `items` で外す。 */
	setToolbar: (options: ToolbarOptions | null): DeviceTask<void> =>
		run("setToolbar", options ?? { items: [] }),
	/** ボタンを押したか、選択肢を選んだとき。 */
	onToolbarPress: (listener: (press: ToolbarPress) => void): (() => void) =>
		onNativeEvent<ToolbarPress>("mac", "toolbar", listener),
	/** 検索欄の文字が変わったとき。 */
	onToolbarSearch: (listener: (search: { id: string; text: string }) => void): (() => void) =>
		onNativeEvent<{ id: string; text: string }>("mac", "toolbarSearch", listener),

	/** メニューバーに項目を出すか、内容を置き換える。 */
	setMenuBarItem: (options: MenuBarItemOptions): DeviceTask<void> => run("setMenuBarItem", options),
	removeMenuBarItem: (): DeviceTask<void> => run("removeMenuBarItem"),
	/** メニューの項目を選んだとき。 */
	onMenuBarSelect: (listener: (id: string) => void): (() => void) =>
		onNativeEvent<string>("mac", "menuBar", listener),
	/** メニューのない項目を押したとき。 */
	onMenuBarPress: (listener: () => void): (() => void) =>
		onNativeEvent("mac", "menuBarPress", () => listener()),
	/** 閉じるボタンで終了せず、メニューバーに残って動き続ける。先に `setMenuBarItem` が必要。 */
	setKeepRunning: (enabled: boolean): DeviceTask<void> => run("setKeepRunning", { enabled }),
	/** 閉じて隠れているウィンドウを戻す。 */
	showWindow: (): DeviceTask<void> => run("showWindow"),
	quit: (): DeviceTask<void> => run("quit"),

	/** Dock のアイコンに重ねる印。`null` で消す。 */
	setBadge: (text: string | null): DeviceTask<void> => run("setBadge", { text }),
	/** Dock のアイコンに重ねる進み具合。0 から 1。`null` で消す。 */
	setProgress: (value: number | null): DeviceTask<void> => run("setProgress", { value }),
	/** Dock のアイコンの右クリックに出す項目。空の配列で消す。 */
	setDockMenu: (items: readonly MacMenuItem[]): DeviceTask<void> => run("setDockMenu", { items }),
	onDockMenuSelect: (listener: (id: string) => void): (() => void) =>
		onNativeEvent<string>("mac", "dockMenu", listener),
	/** ほかのアプリを使っている間、Dock のアイコンを跳ねさせる。`critical` は前に出るまで続ける。 */
	requestAttention: (options: { critical?: boolean } = {}): DeviceTask<void> =>
		run("requestAttention", options),

	/** OS の色のパネルを開く。`color` は最初の色で、`#rrggbb`。 */
	showColors: (options: { color?: string } = {}): DeviceTask<void> => run("showColors", options),
	onColorChange: (listener: (color: string) => void): (() => void) =>
		onNativeEvent<string>("mac", "color", listener),
	/** OS の書体のパネルを開く。 */
	showFonts: (options: { family?: string; size?: number } = {}): DeviceTask<void> =>
		run("showFonts", options),
	onFontChange: (listener: (font: FontChoice) => void): (() => void) =>
		onNativeEvent<FontChoice>("mac", "font", listener),
	/** アプリの名前と版を示す、標準の画面を開く。 */
	showAbout: (): DeviceTask<void> => run("showAbout"),
	/** 表示中の画面を1枚に収めて印刷する画面を開く。 */
	print: (): DeviceTask<void> => run("print"),
};
