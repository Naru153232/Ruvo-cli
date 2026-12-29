// 連絡先の読み取り、追加、更新、削除と、OS の選択画面 (iOS、Android)。
import { callNative, nativeAvailable, promptNative } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

/** 許可の状態。limited は利用者が選んだ連絡先だけを読める。 */
export type PermissionStatus = "notDetermined" | "restricted" | "denied" | "authorized" | "limited";

export type LabeledValue = { label: string; value: string };

export type Contact = {
	id: string;
	givenName?: string;
	familyName?: string;
	middleName?: string;
	organization?: string;
	jobTitle?: string;
	phones?: LabeledValue[];
	emails?: LabeledValue[];
	addresses?: { street: string; city: string; state: string; postalCode: string; country: string }[];
	birthday?: { year: number | null; month: number; day: number };
	/** 小さな写真の base64。 */
	thumbnail?: string;
};

/** 追加と更新で渡す項目。指定しない項目は変えない。 */
export type ContactInput = {
	givenName?: string;
	familyName?: string;
	organization?: string;
	jobTitle?: string;
	phones?: string[];
	emails?: string[];
};

export const Contacts = {
	/** この端末とアプリで使えるか。 */
	isAvailable: (): boolean => nativeAvailable("contacts"),
	status: (): DeviceTask<PermissionStatus> => callNative("contacts", "status"),
	/** OS の許可画面を出す。許可されたら true。 */
	requestAccess: (): DeviceTask<boolean> => callNative("contacts", "requestAccess"),
	/** 名前で探す。search を省くと先頭から limit 件 (既定 100、最大 1000)。 */
	query: (options: { search?: string; limit?: number } = {}): DeviceTask<Contact[]> =>
		callNative("contacts", "query", options),
	get: (id: string): DeviceTask<Contact | null> => callNative("contacts", "get", { id }),
	create: (input: ContactInput): DeviceTask<{ id: string }> => callNative("contacts", "create", input),
	update: (id: string, input: ContactInput): DeviceTask<{ id: string }> =>
		callNative("contacts", "update", { ...input, id }),
	/** 消したら true、見つからなければ false。 */
	remove: (id: string): DeviceTask<boolean> => callNative("contacts", "remove", { id }),
	/** OS の選択画面で一件選んでもらう。許可は要らない。押下の中で呼ぶ。 */
	pick: (): DeviceTask<Contact> => promptNative("contacts", "pick"),
};
