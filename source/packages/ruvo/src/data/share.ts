// OS かブラウザの共有画面に、文字列とリンクを渡す。
import { DeviceError, deviceError, host, submit } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { prompt } from "ruvo/prompt";
import { prepareShare } from "ruvo/share-data";
import type { PreparedShare, ShareContent, ShareService } from "ruvo/share-data";

export type { ShareContent, ShareService } from "ruvo/share-data";

type Browser = {
	isSecureContext?: boolean;
	document?: { hidden?: boolean };
	navigator?: {
		userActivation?: { isActive: boolean };
		share?(data: Partial<PreparedShare>): Promise<void>;
	};
};
const web = globalThis as unknown as Browser;

/** 安全な接続で標準の共有機能を持つブラウザか、対応を申告したホストで使える。 */
function available(): boolean {
	try {
		const info = host()?.hostInfo;

		if (info?.name === "web") {
			return web.isSecureContext === true && typeof web.navigator?.share === "function";
		}

		return info?.share === true;
	} catch {
		return false;
	}
}

/** 空の項目を除いて渡す。開いた画面は利用者が閉じるまで残る。 */
function browser(content: PreparedShare, finish: Finish<void>, fail: Fail): void {
	const navigator = web.navigator;

	if (web.document?.hidden || navigator?.userActivation?.isActive === false) {
		throw new DeviceError("denied");
	}

	if (!navigator?.share) {
		throw new DeviceError("unavailable");
	}

	const { title, text, url } = content;

	navigator.share({
		...(title ? { title } : {}), ...(text ? { text } : {}), ...(url ? { url } : {}),
	}).then(() => finish(), (error: unknown) => fail(deviceError(error)));
}

/** 内容の検査が済んでから、押下一回につき一度だけ画面を開く。 */
function open(content: ShareContent): DeviceTask<void> {
	let prepared: PreparedShare | undefined;

	return prompt<void>(() => {
		prepared = prepareShare(content);

		if (!available()) {
			throw new DeviceError("unavailable");
		}
	}, (finish, fail) => {
		const engine = host();

		if (!engine || !prepared) {
			throw new DeviceError("unavailable");
		}

		if (engine.hostInfo?.name === "web") {
			return browser(prepared, finish, fail);
		}

		const { title, text, url } = prepared;

		return submit(engine, "service", ["share", title, text, url], {
			finish: () => finish(), fail,
		});
	});
}

export const Share: ShareService = { isAvailable: available, open };
