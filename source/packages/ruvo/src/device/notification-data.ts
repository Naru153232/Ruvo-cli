// ローカル通知の型と、テスト用の実装でも共有する入力検査。
import { byteLength, DeviceError } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

export type PermissionName = "notifications";
export type PermissionState = "granted" | "denied" | "prompt";
export type NotificationMessage = Readonly<{
	title: string;
	body?: string;
	/** 置き換えと取り消しに使う名前。英数字と `.`、`_`、`-` の 64 文字まで。 */
	id?: string;
	/** 押したときに開くリンク。OS からのリンクと同じく Router が開く。 */
	link?: string;
	/** 表示と同時に変えるアイコンの数。0 で消す。 */
	badge?: number;
	/** 表示する日時。省略するか過去なら、すぐに出す。1 年先まで。 */
	at?: Date | number;
}>;

/** このアプリで識別子を付けた予約。本文やリンクは一覧に含めない。 */
export type ScheduledNotification = Readonly<{ id: string; at: number; sound: boolean }>;

/** 取り消す識別子と、新規作成または置き換える予約。 */
export type NotificationChanges = Readonly<{
	cancel?: readonly string[];
	schedule?: readonly (NotificationMessage & { id: string; at: Date | number; sound?: boolean })[];
}>;

/** 押された通知。識別子やリンクを付けていなければ、その項目はない。 */
export type NotificationPress = Readonly<{ id?: string; link?: string }>;

/** 検査を通った通知。日時は UNIX 時刻のミリ秒。 */
export type ValidNotification = {
	title: string;
	body: string;
	id?: string;
	link?: string;
	badge?: number;
	at?: number;
};

/** バッジに指定できる最大の数。 */
const MAX_BADGE = 9999;

/** 予約できる最も先の日時。今から 1 年まで。 */
const MAX_DELAY_MS = 366 * 24 * 60 * 60 * 1000;

export interface PermissionManager {
	/** OS の確認画面を開かずに対応状況を調べる。 */
	isAvailable(name: PermissionName): boolean;
	/** 現在の許可状態を問い合わせる。 */
	query(name: PermissionName): DeviceTask<PermissionState>;
	/** 利用者の操作に応じて許可を求める。 */
	request(name: PermissionName, options?: { sound?: boolean }): DeviceTask<PermissionState>;
}

export interface NotificationService {
	/** 端末の通知 API が使えるかを調べる。 */
	isAvailable(): boolean;
	/** 許可を得ている場合だけ、通知を一件投稿する。`at` が先の日時なら予約する。 */
	show(message: NotificationMessage): DeviceTask<void>;
	/** このアプリが ID を付けた予約を取得する。 */
	getScheduled(): DeviceTask<readonly ScheduledNotification[]>;
	/** 予約の変更分を取り消し、再予約の順に反映する。許可画面や即時通知は出さない。 */
	updateScheduled(changes: NotificationChanges): DeviceTask<void>;
	/** 識別子の通知を、予約と表示済みの両方から消す。 */
	cancel(id: string): DeviceTask<void>;
	/** このアプリの通知をすべて消す。 */
	cancelAll(): DeviceTask<void>;
	/** アプリのアイコンの数を変える。0 で消す。対応しない端末では `unavailable`。 */
	setBadge(count: number): DeviceTask<void>;
	/** 通知が押されるたびに呼ぶ処理を登録する。戻り値を呼ぶと解除する。 */
	onPress(listener: (press: NotificationPress) => void): () => void;
}

/** 将来ほかの権限を増やしても未知の名前を通知の許可として扱わない。 */
export function validateName(name: unknown): void {
	if (name !== "notifications") {
		throw new DeviceError("invalid");
	}
}

/** ホストから渡った状態を検証してからアプリに返す。 */
export function permissionState(value: unknown): PermissionState {
	if (value === "prompt" || value === "granted" || value === "denied") {
		return value;
	}

	throw new DeviceError("io");
}

/** 識別子は OS の名前にも使うので、使える文字を限る。 */
export function validateId(id: unknown): string {
	if (typeof id !== "string" || !/^[A-Za-z0-9._-]{1,64}$/.test(id)) {
		throw new DeviceError("invalid");
	}

	return id;
}

/** 0 から上限までの整数だけを受け付ける。 */
export function validateBadge(count: unknown): number {
	if (typeof count !== "number" || !Number.isInteger(count) || count < 0 || count > MAX_BADGE) {
		throw new DeviceError("invalid");
	}

	return count;
}

/** タイトルは一行、本文は改行を許す。NUL や制御文字を OS に渡さない。 */
export function validateMessage(value: unknown): ValidNotification {
	if (!value || typeof value !== "object" || Array.isArray(value)) {
		throw new DeviceError("invalid");
	}

	const { title, body = "", id, link, badge, at } = value as Record<string, unknown>;

	if (typeof title !== "string" || typeof body !== "string") {
		throw new DeviceError("invalid");
	}

	if (byteLength(title, 256) > 256 || byteLength(body, 1024) > 1024) {
		throw new DeviceError("too_large");
	}

	if (!title.trim() || /[\x00-\x1f\x7f\u2028\u2029]/.test(title)
		|| /[\x00-\x09\x0b-\x1f\x7f]/.test(body)) {
		throw new DeviceError("invalid");
	}

	const result: ValidNotification = { title, body };

	if (id !== undefined) {
		result.id = validateId(id);
	}

	if (link !== undefined) {
		if (typeof link !== "string" || !link || /[\x00-\x1f\x7f-\x9f]/.test(link)) {
			throw new DeviceError("invalid");
		}

		if (byteLength(link, 8192) > 8192) {
			throw new DeviceError("too_large");
		}

		result.link = link;
	}

	if (badge !== undefined) {
		result.badge = validateBadge(badge);
	}

	if (at !== undefined) {
		const time = at instanceof Date ? at.getTime() : at;

		if (typeof time !== "number" || !Number.isFinite(time) || time < 0
			|| time > Date.now() + MAX_DELAY_MS) {
			throw new DeviceError("invalid");
		}

		result.at = Math.floor(time);
	}

	return result;
}

/** 予約の変更を一件も送る前に検査し、呼び出し後の引数の変更から切り離す。 */
export function validateChanges(changes: NotificationChanges) {
	if (!changes || typeof changes !== "object" || Array.isArray(changes)) {
		throw new DeviceError("invalid");
	}

	const { cancel = [], schedule = [] } = changes;

	if (!Array.isArray(cancel) || !Array.isArray(schedule)) {
		throw new DeviceError("invalid");
	}

	if (cancel.length > 64 || schedule.length > 64) {
		throw new DeviceError("too_large");
	}

	const ids = new Set<string>();
	/** 同じ識別子は上書きか取り消しのどちらか一回だけ。 */
	function unique(value: unknown): string {
		const id = validateId(value);

		if (ids.has(id)) {
			throw new DeviceError("invalid");
		}

		ids.add(id);
		return id;
	}

	const remove = Array.from(cancel, unique);
	const put = Array.from(schedule, (message) => {
		const valid = validateMessage(message);
		const id = unique(valid.id);
		const sound = message.sound === undefined ? false : message.sound;

		if (typeof sound !== "boolean" || valid.at === undefined || valid.at <= Date.now()) {
			throw new DeviceError("invalid");
		}

		return { item: { ...valid, id, at: valid.at }, sound };
	});

	return { remove, put };
}
