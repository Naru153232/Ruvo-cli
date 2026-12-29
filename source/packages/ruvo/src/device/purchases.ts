// アプリ内課金 (iOS の StoreKit 2)。
import { callNative, fromMillis, mapTask, nativeAvailable, onHeldEvent, promptNative } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

export type ProductType = "consumable" | "nonConsumable" | "autoRenewable" | "nonRenewable" | "unknown";
export type Period = { unit: "day" | "week" | "month" | "year" | "unknown"; value: number };

export type Product = {
	id: string;
	type: ProductType;
	displayName: string;
	description: string;
	/** 地域の通貨で書式化した値段。 */
	displayPrice: string;
	price: number;
	currency: string;
	familyShareable: boolean;
	subscription?: {
		groupId: string;
		period: Period;
		introductoryOffer?: { displayPrice: string; period: Period; periodCount: number };
	};
};

/** 署名を確かめた取引。jws を自分のサーバーでも確かめられる。 */
export type Transaction = {
	id: string;
	originalId: string;
	productId: string;
	purchaseDate: Date;
	expirationDate: Date | null;
	revocationDate: Date | null;
	quantity: number;
	ownership: "purchased" | "familyShared";
	upgraded: boolean;
	appAccountToken: string | null;
	jws: string;
};

export type PurchaseResult =
	| { status: "purchased"; transaction: Transaction }
	| { status: "pending" }
	| { status: "cancelled" };

type RawTransaction = Omit<Transaction, "purchaseDate" | "expirationDate" | "revocationDate"> & {
	purchaseDate: number;
	expirationDate: number | null;
	revocationDate: number | null;
};

/** 時刻を日時にする。 */
function toTransaction(raw: RawTransaction): Transaction {
	return {
		...raw,
		purchaseDate: fromMillis(raw.purchaseDate)!,
		expirationDate: fromMillis(raw.expirationDate),
		revocationDate: fromMillis(raw.revocationDate),
	};
}

export const Purchases = {
	isAvailable: (): boolean => nativeAvailable("purchases"),
	/** 端末の制限で購入できなければ false。 */
	canMakePayments: (): DeviceTask<boolean> => callNative("purchases", "canMakePayments"),
	/** App Store Connect に登録した商品を取得する。最大 100 件。 */
	products: (ids: string[]): DeviceTask<Product[]> => callNative("purchases", "products", { ids }),
	/**
	 * 購入画面を開く。押下の中で呼ぶ。内容を渡し終えたら finish を呼ぶ。
	 * pending は保護者の承認待ちなどで、結果は後で onTransaction に届く。
	 */
	purchase: (
		id: string,
		options: { quantity?: number; appAccountToken?: string } = {},
	): DeviceTask<PurchaseResult> => mapTask(
		promptNative<{ status: string; transaction?: RawTransaction }>("purchases", "purchase", { id, ...options }),
		(result) => (result.transaction
			? { status: "purchased", transaction: toTransaction(result.transaction) }
			: { status: result.status }) as PurchaseResult,
	),
	/** 今有効な権利 (買い切りと有効な購読)。 */
	entitlements: (): DeviceTask<Transaction[]> =>
		mapTask(callNative<RawTransaction[]>("purchases", "entitlements"), (list) => list.map(toTransaction)),
	/** 取引を閉じる。閉じない取引は次の起動でも届き直す。 */
	finish: (transactionId: string): DeviceTask<boolean> =>
		callNative("purchases", "finish", { transactionId }),
	/** App Store と同期して、権利を取り直す。押下の中で呼ぶ。 */
	restore: (): DeviceTask<Transaction[]> =>
		mapTask(promptNative<RawTransaction[]>("purchases", "restore"), (list) => list.map(toTransaction)),
	/** OS の購読の管理画面を開く。押下の中で呼ぶ。 */
	manageSubscriptions: (): DeviceTask<void> => promptNative("purchases", "manageSubscriptions"),
	/** 購入画面の外で確定した取引 (保留の承認、ほかの端末、更新、前回閉じなかった取引)。 */
	onTransaction: (listener: (transaction: Transaction) => void): (() => void) =>
		onHeldEvent<RawTransaction>("purchases", "transaction", (raw) => listener(toTransaction(raw))),
};
