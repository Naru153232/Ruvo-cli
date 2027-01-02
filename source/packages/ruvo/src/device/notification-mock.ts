// OS を呼ばず、許可の回答と表示依頼をメモリだけに記録する。
import { DeviceError, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import {
	permissionState, validateChanges, validateBadge, validateId, validateMessage, validateName,
} from "ruvo/notification-data";
import type {
	NotificationChanges, ScheduledNotification, NotificationMessage, NotificationPress, NotificationService, PermissionManager, PermissionName,
	PermissionState,
} from "ruvo/notification-data";

export type NotificationMock = {
	permissions: PermissionManager;
	notifications: NotificationService;
	/** 投稿と予約の記録。取り消すと除かれる。 */
	readonly posted: readonly NotificationMessage[];
	/** 最後に指定したアイコンの数。 */
	readonly badge: number;
	/** 通知が押されたことにして、登録した処理を呼ぶ。 */
	press(press: NotificationPress): void;
};

/** 実機の設定に触れず、許可、拒否、選択の保留を再現する。 */
export function createNotificationMock(answer: PermissionState): NotificationMock {
	let current: PermissionState = "prompt";
	let badge = 0;
	const posted: (NotificationMessage & { sound?: boolean })[] = [];
	const listeners = new Set<(press: NotificationPress) => void>();
	const permissions: PermissionManager = {
		/** 通知以外の権限は扱わない。 */
		isAvailable(name: PermissionName): boolean {
			return name === "notifications";
		},
		/** 問い合わせは状態を変更しない。 */
		query(name: PermissionName): DeviceTask<PermissionState> {
			return task<PermissionState>((finish) => {
				validateName(name);
				finish(current);
			});
		},
		/** 初回の許可確認で、指定された結果を返す。 */
		request(name: PermissionName): DeviceTask<PermissionState> {
			return task<PermissionState>((finish) => {
				validateName(name);
				current = permissionState(answer);
				finish(current);
			});
		},
	};
	const notifications: NotificationService = {
		/** この代役自体はすべての環境で使える。 */
		isAvailable: () => true,
		/** 記録には検査を通った内容だけを残す。同じ識別子は置き換える。 */
		show(message: NotificationMessage): DeviceTask<void> {
			return task<void>((finish) => {
				const item = validateMessage(message);

				if (current !== "granted") {
					throw new DeviceError("denied");
				}

				const old = item.id === undefined ? -1 : posted.findIndex((p) => p.id === item.id);

				if (old >= 0) {
					posted.splice(old, 1);
				}

				posted.push(item);
				badge = item.badge ?? badge;
				finish();
			});
		},
		/** 未来に予約した記録だけを読み出す。 */
		getScheduled(): DeviceTask<readonly ScheduledNotification[]> {
			return task((finish) => finish(posted.flatMap(({ id, at, sound }) =>
				id && typeof at === "number" && at > Date.now() ? [{ id, at, sound: !!sound }] : [])));
		},
		/** 予約だけを削除し、同じ識別子の内容を更新する。 */
		updateScheduled(changes: NotificationChanges): DeviceTask<void> {
			return task<void>((finish) => {
				const { remove, put } = validateChanges(changes);

				if (put.length > 0 && current !== "granted") {
					throw new DeviceError("denied");
				}

				const changed = new Set([...remove, ...put.map(({ item }) => item.id)]);
				const remaining = posted.filter(({ id, at }) =>
					!id || !changed.has(id) || typeof at !== "number" || at <= Date.now());

				if (remaining.filter(({ at }) => Number(at) > Date.now()).length + put.length > 64) {
					throw new DeviceError("too_large");
				}

				posted.splice(0, posted.length, ...remaining, ...put.map(({ item, sound }) => ({ ...item, sound })));
				finish();
			});
		},
		/** 識別子が同じ記録を除く。 */
		cancel(id: string): DeviceTask<void> {
			return task<void>((finish) => {
				validateId(id);
				const old = posted.findIndex((p) => p.id === id);

				if (old >= 0) {
					posted.splice(old, 1);
				}

				finish();
			});
		},
		/** 記録をすべて除く。 */
		cancelAll(): DeviceTask<void> {
			return task<void>((finish) => {
				posted.length = 0;
				finish();
			});
		},
		/** 許可がある場合だけ数を覚える。 */
		setBadge(count: number): DeviceTask<void> {
			return task<void>((finish) => {
				const value = validateBadge(count);

				if (current !== "granted") {
					throw new DeviceError("denied");
				}

				badge = value;
				finish();
			});
		},
		/** 押下の受け取り先を登録する。 */
		onPress(listener: (press: NotificationPress) => void): () => void {
			listeners.add(listener);
			return () => void listeners.delete(listener);
		},
	};

	return {
		permissions,
		notifications,
		posted,
		/** 呼ぶたびに今の値を返す。 */
		get badge(): number {
			return badge;
		},
		press(press: NotificationPress): void {
			for (const listener of [...listeners]) {
				listener(press);
			}
		},
	};
}
