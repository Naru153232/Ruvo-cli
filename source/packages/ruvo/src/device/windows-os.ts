// Windows だけの機能: アクセントカラー、Mica、タスクバー、通知領域、通知、ファイルの関連付け。
import { callNative, mapTask, nativeAvailable, onNativeEvent } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

/** タイトルバーの背景の素材。`acrylic` は透ける。 */
export type Backdrop = "none" | "mica" | "micaAlt" | "acrylic";
export type ProgressState = "normal" | "paused" | "error";
/** タスクバーのアイコンを右クリックしたときの項目。選ぶと `args` を付けてアプリを起動する。 */
export type JumpTask = { title: string; args: string; description?: string };
export type TrayItem = { id: string; title: string } | "separator";
export type TrayOptions = { tooltip?: string; items?: readonly TrayItem[] };
export type FileAssociation = { extension: string; description: string };

/** 戻り値のない手続きを呼ぶ。 */
function run(method: string, args?: unknown): DeviceTask<void> {
	return mapTask(callNative<null>("windows", method, args), () => undefined);
}

export const Windows = {
	isAvailable: (): boolean => nativeAvailable("windows"),
	/** 利用者が選んだアクセントカラー。`#rrggbb`。 */
	accentColor: (): DeviceTask<string> => callNative("windows", "accentColor"),
	onAccentColorChange: (listener: (color: string) => void): (() => void) =>
		onNativeEvent<string>("windows", "accentColor", listener),
	/** Windows 11 だけ。中身は不透明に描くので、タイトルバーに現れる。 */
	setBackdrop: (backdrop: Backdrop): DeviceTask<void> => run("setBackdrop", { backdrop }),
	/** 0 から 1 の進み具合。`"indeterminate"` は不定、`null` は消す。 */
	setProgress: (
		value: number | "indeterminate" | null, state: ProgressState = "normal",
	): DeviceTask<void> => run("setProgress", { value, state }),
	/** 8 件まで。空の配列で消す。 */
	setJumpList: (tasks: readonly JumpTask[]): DeviceTask<void> => run("setJumpList", { tasks }),
	/** 通知領域のアイコンを使って通知を出す。 */
	showNotification: (title: string, body: string): DeviceTask<void> =>
		run("showNotification", { title, body }),
	onNotificationClick: (listener: () => void): (() => void) =>
		onNativeEvent("windows", "notificationClick", () => listener()),
	/** 通知領域にアイコンを出すか、内容を置き換える。 */
	setTray: (options: TrayOptions = {}): DeviceTask<void> => run("setTray", options),
	removeTray: (): DeviceTask<void> => run("removeTray"),
	/**
	 * 閉じるボタンを押しても終了せず、通知領域に残って動き続ける。先に setTray が必要。
	 * アイコンを左クリックするとウィンドウが戻る。
	 */
	setKeepRunning: (enabled: boolean): DeviceTask<void> => run("setKeepRunning", { enabled }),
	/** 閉じて隠れているウィンドウを戻す。 */
	showWindow: (): DeviceTask<void> => run("showWindow"),
	/** アプリを終える。通知領域のメニューの「終了」などで使う。 */
	quit: (): DeviceTask<void> => run("quit"),
	/** アイコンを左クリックしたとき。 */
	onTrayClick: (listener: () => void): (() => void) =>
		onNativeEvent("windows", "trayClick", () => listener()),
	/** メニューの項目を選んだとき。 */
	onTraySelect: (listener: (id: string) => void): (() => void) =>
		onNativeEvent<string>("windows", "tray", listener),
	/** 「プログラムから開く」の候補に加える。既定のアプリは変えない。 */
	associateFile: (association: FileAssociation): DeviceTask<void> =>
		run("associateFile", association),
	removeFileAssociation: (extension: string): DeviceTask<void> =>
		run("removeFileAssociation", { extension }),
	/** 起動時に渡された引数。ジャンプリストや、ファイルから開いたときに使う。 */
	launchArguments: (): DeviceTask<string[]> => callNative("windows", "launchArguments"),
	/** 起動時に渡されたファイルの内容。UTF-8 で 512 KiB まで。なければ null。 */
	readLaunchFile: (): DeviceTask<{ name: string; text: string } | null> =>
		callNative("windows", "readLaunchFile"),
};
