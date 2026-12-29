// 共有する内容を検査する。ファイルやアプリ内の経路は扱わない。
import { DeviceError, byteLength } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

export type ShareContent = Readonly<{
	/** 件名などに使われる短い題名。使わない共有先もある。 */
	title?: string;
	text?: string;
	/** https のリンク。 */
	url?: string;
}>;

export interface ShareService {
	/** 共有画面を開かずに、環境の対応だけを調べる。 */
	isAvailable(): boolean;
	/** 共有画面を開く。閉じただけなら cancelled。共有先での送信の成否は分からない。 */
	open(content: ShareContent): DeviceTask<void>;
}

/** 省略した項目を空文字にそろえた内容。 */
export type PreparedShare = Readonly<{ title: string; text: string; url: string }>;

const ADDRESS = /^https:\/\/[A-Za-z0-9.:[\]-]+(?:[/?][!"$-[\]-~]*)?(?:#[!-~]*)?$/;

/** 文字列かリンクのどちらかを必須にする。 */
export function prepareShare(content: unknown): PreparedShare {
	if (!content || typeof content !== "object") {
		throw new DeviceError("invalid");
	}

	const { title = "", text = "", url = "" } = content as Record<string, unknown>;

	if (typeof title !== "string" || typeof text !== "string" || typeof url !== "string"
		|| (!text && !url) || text.includes("\0") || /[\u0000-\u001f\u007f-\u009f]/.test(title)) {
		throw new DeviceError("invalid");
	}

	if (byteLength(title, 256) > 256 || byteLength(text, 65_536) > 65_536 || url.length > 8192) {
		throw new DeviceError("too_large");
	}

	if (url && !ADDRESS.test(url)) {
		throw new DeviceError("invalid");
	}

	return { title, text, url };
}
