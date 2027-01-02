// ファイルを、OS の標準の画面で開いて見せる (iOS の Quick Look)。
import { readDocument } from "ruvo/document-data";
import type { DocumentSource } from "ruvo/document-data";
import { callNative, nativeAvailable } from "ruvo/native";
import { DeviceError } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { prompt } from "ruvo/prompt";

export type { DocumentSource } from "ruvo/document-data";

export type PreviewOptions = {
	/** 種類を決める拡張子を含む名前。省略すると、素材か保存したファイルの名前。 */
	name?: string;
	/** 画面の上に出す題名。省略すると名前。 */
	title?: string;
};

/** ファイルのプレビューを開けるか。 */
export function isPreviewAvailable(): boolean {
	return nativeAvailable("quickLook");
}

/** 拡張子のある、パスを含まない名前だけを渡す。 */
function nameOf(name: string): string {
	const isPlain = name.length <= 96 && !/[\\/:\u0000-\u001f]/.test(name);

	if (!isPlain || !/^[^.].*\.[A-Za-z0-9]{1,10}$/.test(name)) {
		throw new DeviceError("invalid");
	}

	return name;
}

/**
 * ファイルを開いて見せ、利用者が閉じたら完了する。押下の処理の中で呼ぶ。
 *
 * 渡せるのは、import した素材、`{ file: "名前" }` (ruvo/files)、`{ data, name }`。
 */
export function previewFile(
	source: DocumentSource, options: PreviewOptions = {},
): DeviceTask<void> {
	return prompt<void>(() => {
		if (!isPreviewAvailable()) {
			throw new DeviceError("unavailable");
		}
	}, (finish, fail) => {
		const reading = readDocument(source);
		let step: { cancel(): void } = reading;
		let cancelled = false;

		reading.then((found) => {
			// 読み取りが完了しても、ここが呼ばれるまでに表示を取り消せる。
			if (cancelled) {
				return;
			}

			const name = nameOf(options.name ?? found.name);
			// 中身は大きいので、画面を開く手続きだけは引数の上限を広げてある。
			const showing = callNative("quickLook", "open", {
				name, title: (options.title ?? name).slice(0, 100), data: found.data,
			});

			step = showing;
			return showing;
		}).then(() => finish(), fail);

		return () => {
			cancelled = true;
			step.cancel();
		};
	});
}
