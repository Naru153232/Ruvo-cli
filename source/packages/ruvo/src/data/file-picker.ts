// ruvo/file-picker。利用者が選んだファイルを読み、選んだ場所へ書き出す。
import { DeviceError, deviceError, host, submit } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { prompt } from "ruvo/prompt";
import { decodeBase64, MAX_BYTES } from "ruvo/file-data";
import { pickKind, prepareExport } from "ruvo/file-picker-data";
import type { FilePickerService, PickedFile, PickKind } from "ruvo/file-picker-data";

export { DeviceError } from "ruvo/operation";
export type { FilePickerService, PickedFile, PickKind } from "ruvo/file-picker-data";

type Input = {
	type: string;
	accept: string;
	files: ArrayLike<{ name: string; size: number; arrayBuffer(): Promise<ArrayBuffer> }> | null;
	onchange: (() => void) | null;
	oncancel: (() => void) | null;
	click(): void;
};
type Anchor = { href: string; download: string; click(): void };
type Browser = {
	document?: { createElement(name: string): unknown };
	Blob: new (parts: Uint8Array[]) => unknown;
	URL: { createObjectURL(blob: unknown): string; revokeObjectURL(url: string): void };
	setTimeout(run: () => void, delay: number): unknown;
};

const web = globalThis as unknown as Browser;
const accepts: Record<PickKind, string> = { any: "", image: "image/*", text: "text/*" };

/** ブラウザか、対応を申告したホストで使える。 */
function available(): boolean {
	const info = host()?.hostInfo;

	return info?.name === "web" ? !!web.document : info?.picker === true;
}

/** ブラウザの選ぶ画面を開く。 */
function browserPick(kind: PickKind, finish: Finish<PickedFile>, fail: Fail): () => void {
	const input = web.document!.createElement("input") as Input;
	let cancelled = false;

	input.type = "file";
	input.accept = accepts[kind];
	input.oncancel = () => fail(new DeviceError("cancelled"));
	input.onchange = () => {
		const file = input.files?.[0];

		if (!file) {
			return fail(new DeviceError("cancelled"));
		}

		if (file.size > MAX_BYTES) {
			return fail(new DeviceError("too_large"));
		}

		file.arrayBuffer().then((content) => {
			if (!cancelled) {
				finish({ name: file.name, data: new Uint8Array(content) });
			}
		}, (error: unknown) => fail(deviceError(error)));
	};
	input.click();
	return () => { cancelled = true; };
}

/** ブラウザはダウンロードにする。保存されたかどうかは分からない。 */
function browserSave(name: string, data: Uint8Array): void {
	const link = web.document!.createElement("a") as Anchor;
	const url = web.URL.createObjectURL(new web.Blob([data]));

	link.href = url;
	link.download = name;
	link.click();
	web.setTimeout(() => web.URL.revokeObjectURL(url), 60_000);
}

/** ホストの返事を読み、形式が違えば corrupt にする。 */
function picked(value: string | null): PickedFile {
	try {
		const result = JSON.parse(value ?? "") as { name?: unknown; data?: unknown };

		if (typeof result.name !== "string" || typeof result.data !== "string") {
			throw new DeviceError("corrupt");
		}

		return { name: result.name, data: decodeBase64(result.data) };
	} catch {
		throw new DeviceError("corrupt");
	}
}

/** 内容の検査が済んでから、押下一回につき一度だけ画面を開く。 */
export const FilePicker: FilePickerService = {
	isAvailable: available,
	pick(options): DeviceTask<PickedFile> {
		let kind: PickKind = "any";

		return prompt<PickedFile>(() => {
			kind = pickKind(options);

			if (!available()) {
				throw new DeviceError("unavailable");
			}
		}, (finish, fail) => {
			const engine = host()!;

			if (engine.hostInfo?.name === "web") {
				return browserPick(kind, finish, fail);
			}

			return submit(engine, "service", ["pickFile", kind], {
				finish: (value) => {
					try {
						finish(picked(value));
					} catch (error) {
						fail(deviceError(error));
					}
				},
				fail,
			});
		});
	},
	save(name, data): DeviceTask<void> {
		let prepared: { name: string; data: string } | undefined;

		return prompt<void>(() => {
			prepared = prepareExport(name, data);

			if (!available()) {
				throw new DeviceError("unavailable");
			}
		}, (finish, fail) => {
			const engine = host()!;

			if (engine.hostInfo?.name === "web") {
				browserSave(prepared!.name, decodeBase64(prepared!.data));
				return finish();
			}

			return submit(engine, "service", ["exportFile", prepared!.name, prepared!.data], {
				finish: () => finish(), fail,
			});
		});
	},
};
