// 利用者が選ぶファイルの読み込みと書き出しの型と検査。場所はアプリに渡さない。
import { DeviceError } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { encodeBase64, MAX_BYTES, validateName } from "ruvo/file-data";

/** 選ぶ画面に出す種類。 */
export type PickKind = "any" | "image" | "text";

export type PickedFile = Readonly<{
	/** 表示名。保存先の名前には、そのまま使えないことがある。 */
	name: string;
	data: Uint8Array;
}>;

export interface FilePickerService {
	/** 画面を開かずに、環境の対応だけを調べる。 */
	isAvailable(): boolean;
	/** 一件を選ぶ。閉じただけなら cancelled。4 MiB を超えると too_large。 */
	pick(options?: Readonly<{ kind?: PickKind }>): DeviceTask<PickedFile>;
	/** 利用者が選ぶ場所へ書き出す。閉じただけなら cancelled。 */
	save(name: string, data: Uint8Array): DeviceTask<void>;
}

/** 指定がなければ、すべての種類にする。 */
export function pickKind(options?: Readonly<{ kind?: PickKind }>): PickKind {
	const kind = options?.kind ?? "any";

	if (kind !== "any" && kind !== "image" && kind !== "text") {
		throw new DeviceError("invalid");
	}

	return kind;
}

/** 呼び出した時点の内容を Base64 に固定する。 */
export function prepareExport(name: string, data: Uint8Array): { name: string; data: string } {
	validateName(name);

	if (!(data instanceof Uint8Array)) {
		throw new DeviceError("invalid");
	}

	if (data.length > MAX_BYTES) {
		throw new DeviceError("too_large");
	}

	return { name, data: encodeBase64(data) };
}
