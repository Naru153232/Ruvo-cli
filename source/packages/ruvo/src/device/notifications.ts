// 端末内のローカル通知。確認と投稿を分け、アプリの起動だけでは許可を求めない。
// 投稿のときに未確認なら、その場で尋ねる。
// 予約、取り消し、バッジ、押したときの受け取りにも対応する。
import { onAppEvent } from "ruvo/app";
import { DeviceError, deviceError, host, submit, takeGesture, task } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { runtime } from "ruvo/runtime";
import {
	permissionState, validateChanges, validateBadge, validateId, validateMessage, validateName,
} from "ruvo/notification-data";
import type {
	NotificationChanges, ScheduledNotification, NotificationMessage, NotificationPress, NotificationService, PermissionManager, PermissionName,
	PermissionState, ValidNotification,
} from "ruvo/notification-data";

export type {
	NotificationChanges, ScheduledNotification, NotificationMessage, NotificationPress, NotificationService, PermissionManager, PermissionName,
	PermissionState,
} from "ruvo/notification-data";

type WebNotice = { onclick: (() => void) | null; close?(): void };

type WebNotifications = {
	new(title: string, options: { body: string; silent: boolean; tag: string }): WebNotice;
	readonly permission: string;
	requestPermission(): Promise<string>;
};

type Browser = {
	Notification?: WebNotifications;
	isSecureContext?: boolean;
	navigator?: {
		userActivation?: { isActive: boolean };
		setAppBadge?(count: number): Promise<void>;
		clearAppBadge?(): Promise<void>;
	};
};

/** このページで出した Web の通知。取り消しに使う。 */
const shown = new Map<string, WebNotice>();

/** 安全な接続で標準の通知 API がある場合に限りブラウザを利用する。 */
function browserNotifications(): WebNotifications | undefined {
	const web = globalThis as unknown as Browser;
	const api = web.Notification;

	if (!web.isSecureContext || typeof api !== "function" || typeof api.requestPermission !== "function") {
		return;
	}

	return api;
}

/** 対応していることと、利用者が通知を許可したことは別々に確認する。 */
function available(): boolean {
	try {
		const info = host()?.hostInfo;

		return info?.name === "web" ? !!browserNotifications() : !!info?.notifications;
	} catch {
		return false;
	}
}

/** ブラウザの「未選択」を共通の状態に変換する。 */
function webState(value: string): PermissionState {
	return permissionState(value === "default" ? "prompt" : value);
}

/** Web ではブラウザが実際に受け取った操作かも確認する。 */
function checkActivation(): void {
	const web = globalThis as unknown as Browser;

	if (web.navigator?.userActivation?.isActive === false) {
		throw new DeviceError("denied");
	}
}

/** 遅れて届く値が不正でも Promise を完了し、処理待ちを残さない。 */
function receive(finish: Finish<PermissionState>, fail: Fail): Finish<string | null> {
	return (value: string | null): void => {
		try {
			finish(permissionState(value));
		} catch (error) {
			fail(deviceError(error));
		}
	};
}

/** 状態の照会はいつでも、許可を求める処理はボタン操作から一度だけ行う。 */
function permission(name: PermissionName, request: boolean, sound = false): DeviceTask<PermissionState> {
	const gesture = runtime.gesture;

	return task<PermissionState>((finish, fail) => {
		validateName(name);
		const engine = host();

		if (!engine || !available()) {
			throw new DeviceError("unavailable");
		}

		if (request) {
			takeGesture(gesture, "prompt");
		}

		if (engine.hostInfo?.name !== "web") {
			return submit(engine, "notification", [request ? (sound ? "requestSound" : "request") : "query"], {
				finish: receive(finish, fail), fail,
			});
		}

		const api = browserNotifications();

		if (!api) {
			throw new DeviceError("unavailable");
		}

		const current = webState(api.permission);

		if (!request || current !== "prompt") {
			return finish(current);
		}

		checkActivation();
		api.requestPermission().then(webState).then(finish, (error: unknown) => fail(deviceError(error)));
		return undefined;
	});
}

export const Permissions: PermissionManager = {
	/** この名前に対応する許可画面を提供できるかを返す。 */
	isAvailable(name: PermissionName): boolean {
		return name === "notifications" && available();
	},
	/** 確認画面を表示しない。 */
	query(name: PermissionName): DeviceTask<PermissionState> {
		return permission(name, false);
	},
	/** 利用者が拒否した場合も、その状態を呼び出し元へ返す。 */
	request(name: PermissionName, options?: { sound?: boolean }): DeviceTask<PermissionState> {
		return permission(name, true, options?.sound === true);
	},
};

/** ブラウザの通知が押されたら、ネイティブと同じ順で購読先と Router に伝える。 */
function webPress(id: string | undefined, link: string | undefined): void {
	/** アプリ全体の購読先に渡す。 */
	const notify = (type: string, payload: object): void => {
		for (const listener of [...(runtime.listeners.get(type) ?? [])]) {
			listener({ ...payload, type, preventDefault: () => undefined });
		}
	};

	runtime.pressed = { id, link };
	notify("notification", { id, link });

	if (link) {
		runtime.link = link;
		notify("link", { url: link });
	}
}

/** ブラウザは予約できないので、すぐに出す通知だけを扱う。 */
function webShow(message: ValidNotification): void {
	const api = browserNotifications();

	if (!api) {
		throw new DeviceError("unavailable");
	}

	if (message.at !== undefined && message.at > Date.now()) {
		throw new DeviceError("unavailable");
	}

	if (api.permission !== "granted") {
		throw new DeviceError("denied");
	}

	const { id, link, title, body, badge } = message;
	const tag = id === undefined ? "ruvo.local" : "ruvo.app." + id;

	try {
		const notice = new api(title, { body, silent: true, tag });

		notice.onclick = () => webPress(id, link);

		shown.set(tag, notice);
	} catch (error) {
		if (error instanceof TypeError) {
			throw new DeviceError("unavailable");
		}

		throw error;
	}

	if (badge !== undefined) {
		// 通知は出せたので、アイコンの数を変えられないブラウザでも失敗にしない。
		webBadge(badge)?.catch(() => undefined);
	}
}

/** 対応するブラウザだけがアイコンの数を変える。 */
function webBadge(count: number): Promise<void> | undefined {
	const navigator = (globalThis as unknown as Browser).navigator;

	return count === 0 ? navigator?.clearAppBadge?.() : navigator?.setAppBadge?.(count);
}

/** 結果に値のない依頼をホストに送る。 */
function send(finish: Finish<void>, fail: Fail, args: unknown[]): () => void {
	const engine = host();

	if (!engine || !available()) {
		throw new DeviceError("unavailable");
	}

	return submit(engine, "notification", args, {
		finish: (value) => value === null ? finish() : fail(new DeviceError("io")), fail,
	});
}

/** 拒否されたら一度だけ許可を尋ね、得られたら出し直す。拒否済みなら画面は出ない。 */
function sendAsking(finish: Finish<void>, fail: Fail, args: unknown[]): () => void {
	let stop: (() => void) | undefined;
	let stopped = false;

	stop = send(finish, (error) => {
		const engine = host();

		if (stopped || error.code !== "denied" || !engine) {
			return fail(error);
		}

		stop = submit(engine, "notification", ["request"], {
			finish: receive((state) => {
				if (state !== "granted") {
					return fail(error);
				}

				stop = send(finish, fail, args);
			}, fail),
			fail,
		});
	}, args);

	return () => {
		stopped = true;
		stop?.();
	};
}

/** 取り消しは許可画面を出さないので、いつでも呼べる。 */
function remove(all: boolean, id?: unknown): DeviceTask<void> {
	return task<void>((finish, fail) => {
		const tag = all ? undefined : "ruvo.app." + validateId(id);

		if (!available()) {
			throw new DeviceError("unavailable");
		}

		if (host()?.hostInfo?.name !== "web") {
			return send(finish, fail, all ? ["removeAll"] : ["remove", id]);
		}

		for (const [key, notice] of [...shown]) {
			if (tag === undefined || key === tag) {
				notice.close?.();
				shown.delete(key);
			}
		}

		return finish();
	});
}

export const Notifications: NotificationService = {
	isAvailable: available,
	/** 許可の申請は行わず、OS に残っている識別子付きの予約だけを取得する。 */
	getScheduled(): DeviceTask<readonly ScheduledNotification[]> {
		return task((finish, fail) => {
			const engine = host();

			if (!engine || !available() || engine.hostInfo?.name === "web") {
				throw new DeviceError("unavailable");
			}

			return submit(engine, "notification", ["scheduled"], {
				fail,
				/** ホストが返した日時と識別子を検査する。 */
				finish(value) {
					try {
						const rows: unknown = JSON.parse(value ?? "null");

						if (!Array.isArray(rows) || rows.length > 64) {
							throw new DeviceError("io");
						}

						finish(rows.map(([id, at, sound]) => {
							if (!Number.isSafeInteger(at) || at < 0 || typeof sound !== "boolean") {
								throw new DeviceError("io");
							}

							return { id: validateId(id), at, sound };
						}));
					} catch {
						fail(new DeviceError("io"));
					}
				},
			});
		});
	},
	/** 先に全件を検査する。中止時は未着手の操作を止め、OS が受け付けた変更は残す。 */
	updateScheduled(changes: NotificationChanges): DeviceTask<void> {
		return task<void>((finish, fail) => {
			const { remove, put } = validateChanges(changes);

			if (!available() || host()?.hostInfo?.name === "web") {
				throw new DeviceError("unavailable");
			}

			const queue = [
				...remove.map((id) => ["unschedule", id]),
				...put.map(({ item, sound }) => ["schedule", item, sound]),
			];
			let stop: (() => void) | undefined;
			let cancelled = false;

			/** 一つ前の依頼が完了してから次の一件を渡す。 */
			function next(): void {
				if (cancelled) {
					return;
				}

				const args = queue.shift();

				if (!args) {
					return finish();
				}

				try {
					stop = send(next, fail, args);
				} catch (error) {
					fail(deviceError(error));
				}
			}

			if (put.length > 0) {
				const permission = Permissions.query("notifications");

				stop = () => permission.cancel();
				void permission.then((state) => state === "granted" ? next() : fail(new DeviceError("denied")), fail);
			} else {
				next();
			}

			return () => {
				cancelled = true;
				stop?.();
			};
		});
	},
	/** 許可をまだ尋ねていなければ、ここで尋ねる。拒否されていれば失敗する。 */
	show(message: NotificationMessage): DeviceTask<void> {
		const gesture = runtime.gesture;

		return task<void>((finish, fail) => {
			const valid = validateMessage(message);
			const engine = host();

			if (!engine || !available()) {
				throw new DeviceError("unavailable");
			}

			takeGesture(gesture, "prompt");

			if (engine.hostInfo?.name !== "web") {
				const { title, body, ...extra } = valid;
				// 追加の指定がなければ、従来の即時通知をそのまま使う。
				const args = Object.keys(extra).length === 0 ? ["show", title, body] : ["post", valid];

				return sendAsking(finish, fail, args);
			}

			checkActivation();
			const api = browserNotifications();

			if (api?.permission === "default") {
				let stopped = false;

				api.requestPermission().then(() => {
					// 許可画面の間に中止されたら投稿しない。
					if (!stopped) {
						webShow(valid);
						finish();
					}
				}).catch((error: unknown) => fail(deviceError(error)));
				return () => {
					stopped = true;
				};
			}

			webShow(valid);
			return finish();
		});
	},
	/** 識別子の通知を消す。 */
	cancel(id: string): DeviceTask<void> {
		return remove(false, id);
	},
	/** このアプリの通知をすべて消す。 */
	cancelAll(): DeviceTask<void> {
		return remove(true);
	},
	/** アイコンの数を変える。ネイティブでは通知の許可が必要。 */
	setBadge(count: number): DeviceTask<void> {
		return task<void>((finish, fail) => {
			const valid = validateBadge(count);

			if (!available()) {
				throw new DeviceError("unavailable");
			}

			if (host()?.hostInfo?.name !== "web") {
				return send(finish, fail, ["badge", valid]);
			}

			const changed = webBadge(valid);

			if (!changed) {
				throw new DeviceError("unavailable");
			}

			changed.then(() => finish(), (error: unknown) => fail(deviceError(error)));
			return undefined;
		});
	},
	/** 起動のもとになった押下は、最初の購読で一度だけ受け取る。 */
	onPress(listener: (press: NotificationPress) => void): () => void {
		/** 値のない項目は省いて渡す。 */
		const receive = ({ id, link }: { id?: string | null; link?: string | null }): void => {
			runtime.pressed = undefined;
			listener({ ...(id ? { id } : {}), ...(link ? { link } : {}) });
		};
		const stop = onAppEvent("notification", receive);
		const waiting = runtime.pressed;

		if (waiting) {
			receive(waiting);
		}

		return stop;
	},
};
