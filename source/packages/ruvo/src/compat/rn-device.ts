// ruvo/rn-device。React Native の Linking と Share。
import { onAppEvent } from "ruvo/app";
import { Linking as RuvoLinking } from "ruvo/linking";
import { runtime } from "ruvo/runtime";
import { Share as RuvoShare } from "ruvo/share";

const SCHEMES = /^(?:https?:\/\/|mailto:|tel:|sms:)/;

export const Linking = {
	openURL(url: string): Promise<void> {
		return RuvoLinking.openURL(url);
	},
	canOpenURL(url: string): Promise<boolean> {
		return Promise.resolve(RuvoLinking.isAvailable() && SCHEMES.test(url));
	},
	getInitialURL(): Promise<string | null> {
		return Promise.resolve(runtime.link ?? null);
	},
	addEventListener(_type: "url", listener: (event: { url: string }) => void) {
		return { remove: onAppEvent("link", (event) => listener({ url: event.url })) };
	},
};

export const Share = {
	sharedAction: "sharedAction",
	dismissedAction: "dismissedAction",
	/** 共有の画面を開く。リンクは https だけ。 */
	share(
		content: { message?: string; url?: string; title?: string },
		_options?: unknown,
	): Promise<{ action: string }> {
		const { title = "", message: text = "", url = "" } = content;

		return RuvoShare.open({ title, text, url }).then(
			() => ({ action: Share.sharedAction }),
			(error: { code?: string }) => {
				if (error.code === "cancelled") {
					return { action: Share.dismissedAction };
				}

				throw error;
			},
		);
	},
};
