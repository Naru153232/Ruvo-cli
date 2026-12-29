// デスクトップのメニューバーに加えるメニュー。標準のメニューはホストが用意する。
import { onAppEvent } from "ruvo/app";
import { DeviceError, host } from "ruvo/operation";
import { isTitle } from "ruvo/window";

export type MenuItem = {
	title: string;
	/** Command（macOS 以外は Ctrl）と一緒に押すキー。英数字か記号の1文字。 */
	key?: string;
	shift?: boolean;
	alt?: boolean;
	disabled?: boolean;
	/** 選択中の印を付ける。 */
	checked?: boolean;
	onSelect(): void;
};

export type Menu = {
	title: string;
	/** 「編集」より前に置く。省略すると「編集」の後に並べる。 */
	beforeEdit?: boolean;
	/** `"separator"` は区切り線になる。 */
	items: ReadonlyArray<MenuItem | "separator">;
};

type Handler = () => void;
type Prepared = { menus: unknown[]; handlers: Handler[] };

const MAX_MENUS = 32;
const MAX_ITEMS = 256;
const EMPTY: Prepared = { menus: [], handlers: [] };

/** 解除されていない指定。最後のものだけを表示する。 */
const requests: Prepared[] = [];
let sent = "[]";

/** いま表示するメニューを返す。 */
function current(): Prepared {
	return requests[requests.length - 1] ?? EMPTY;
}

/** 表示する内容が変わったときだけホストに渡す。処理だけの変更では作り直さない。 */
function update(): void {
	const { menus } = current();
	const next = JSON.stringify(menus);

	if (next !== sent) {
		sent = next;
		host()?.commit([["menu", 0, menus]]);
	}
}

/** 省略できる真偽値を読む。 */
function flag(value: unknown): boolean {
	if (value !== undefined && typeof value !== "boolean") {
		throw new DeviceError("invalid");
	}

	return value ?? false;
}

/** 項目を検査し、選んだときの処理に番号を付ける。 */
function prepareItem(item: MenuItem | "separator", handlers: Handler[]): unknown {
	if (item === "separator") {
		return null;
	}

	if (typeof item !== "object" || item === null) {
		throw new DeviceError("invalid");
	}

	const { title, key, onSelect } = item;
	const isKey = key === undefined || (typeof key === "string" && /^[!-~]$/.test(key));

	if (!isTitle(title) || !isKey || typeof onSelect !== "function") {
		throw new DeviceError("invalid");
	}

	const id = handlers.push(onSelect) - 1;

	return {
		id, title, key: key?.toLowerCase() ?? null, shift: flag(item.shift), alt: flag(item.alt),
		disabled: flag(item.disabled), checked: flag(item.checked),
	};
}

/** 型を通らない値を拒否し、後で書き換えられても変わらないように写す。 */
function prepare(menus: readonly Menu[]): Prepared {
	const handlers: Handler[] = [];

	if (!Array.isArray(menus) || menus.length > MAX_MENUS) {
		throw new DeviceError("invalid");
	}

	const prepared = menus.map((menu: Menu) => {
		if (typeof menu !== "object" || menu === null) {
			throw new DeviceError("invalid");
		}

		const { title, beforeEdit, items } = menu;

		if (!isTitle(title) || !Array.isArray(items) || items.length > MAX_ITEMS) {
			throw new DeviceError("invalid");
		}

		return {
			title, beforeEdit: flag(beforeEdit),
			items: items.map((item) => prepareItem(item, handlers)),
		};
	});

	return { menus: prepared, handlers };
}

export const MenuBar = {
	/** メニューを加えられるホストか。対応しない環境では指定を無視する。 */
	isAvailable(): boolean {
		return !!host()?.hostInfo?.menu;
	},
	/**
	 * メニューを加え、取り消す関数を返す。重ねて指定したときは、最後のものだけを表示する。
	 * `useEffect` から返せば、その部品を表示している間だけ有効になる。
	 */
	apply(menus: readonly Menu[]): () => void {
		const request = prepare(menus);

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

onAppEvent("menu", ({ id }: { id: number }) => current().handlers[id]?.());

/** 開発時の再読み込みで前のコードが捨てられるとき、加えたメニューも消す。 */
function cleanup(): void {
	requests.length = 0;
	update();
}
host()?.onDispose?.(cleanup);
