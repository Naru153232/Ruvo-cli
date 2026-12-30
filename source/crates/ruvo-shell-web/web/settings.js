/**
 * 開発ページと同じ配信元からだけ接続先を取得する。
 * ブラウザの履歴やストレージには保存せず、ページの再読み込み時に取り直す。
 */

/** @typedef {{ url: string, token: string, storageScope?: string }} DevSettings */

/**
 * CLI から返った接続先が開発用のローカル WebSocket かを検査する。
 *
 * @param {unknown} input 設定の JSON
 * @returns {DevSettings | null} 正しい場合だけ接続に必要な値を返す
 */
export function parseSettings(input) {
	if (!input || typeof input !== "object" || !("url" in input) || !("token" in input)) {
		return null;
	}

	const { url, token } = input;

	if (typeof url !== "string" || typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token)) {
		return null;
	}

	try {
		const socket = new URL(url);

		if (socket.protocol !== "ws:" || socket.hostname !== "127.0.0.1" || !socket.port) {
			return null;
		}

		if (
			socket.username ||
			socket.password ||
			socket.search ||
			socket.hash ||
			socket.pathname !== "/"
		) {
			return null;
		}

		if (!("storageScope" in input)) {
			return { url, token };
		}

		const { storageScope } = input;

		if (typeof storageScope !== "string" || !/^[0-9a-f]{64}$/.test(storageScope)) {
			return null;
		}

		return { url, token, storageScope };
	} catch {
		return null;
	}
}

/**
 * 他のオリジンへのリダイレクトとキャッシュ利用を抑止する。
 *
 * @param {AbortSignal} [signal] ホスト停止時に読み込みを取り消す
 * @returns {Promise<DevSettings | null>} 配信中のセッションに限り有効な情報
 */
export async function loadSettings(signal) {
	const response = await fetch("/__ruvo/dev.json", {
		signal,
		mode: "same-origin",
		credentials: "omit",
		cache: "no-store",
		redirect: "error",
		headers: { "X-Ruvo-Dev": "1" },
	});

	return response.ok ? parseSettings(await response.json()) : null;
}
