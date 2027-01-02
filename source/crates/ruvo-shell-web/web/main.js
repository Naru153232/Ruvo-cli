/**
 * Web ホストの入口。Engine を読み込み、入力、画面の変化、開発サーバーをつなぐ。
 */

import { Connection } from "./connection.js";
import { showDiagnostic } from "./diagnostics.js";
import { openPath } from "./entry-path.js";
import { createEvaluator } from "./evaluate.js";
import { createMediaImports } from "./media.js";
import { loadSettings } from "./settings.js";

/** この回数だけ続けてつながらなければ、開発者に知らせる。 */
const FAILURES_BEFORE_NOTICE = 3;

/** ページを開始する。 */
async function start() {
	let settings = await loadSettings();

	if (!settings) {
		showDiagnostic((navigator.language.startsWith("ja") ? "接続先がありません。`ruvo dev web` が開いた URL から開いてください。" : "No server address. Open the URL that `ruvo dev web` opened."));
		return;
	}

	// 有効な開発セッションだけで、描画や入力の部品と Engine を同時に読み込む。
	const loading = new AbortController();
	const [module, { mount }] = await Promise.all([
		import("./engine.js").then(({ compileEngine }) => compileEngine(loading.signal)),
		import("./surface.js"),
	]).catch((error) => {
		loading.abort();
		throw error;
	});
	const evaluate = createEvaluator();
	/** @type {import("./wasm-host.js").WasmHost | null} */
	let host = null;
	/** @type {number | null} */
	let pending = null;
	let hasNotice = false;
	const { storageScope } = settings;

	/**
	 * 接続先を取り直す。サーバーを起動し直すと、接続先とトークンが変わる。
	 *
	 * @returns {Promise<string | null>} 接続先。今はつなげなければ null
	 */
	const findUrl = async () => {
		const next = await loadSettings(host?.signal);

		if (!next || host?.hasFailed) {
			return null;
		}

		// 同じポートで別のプロジェクトが始まった。状態と保存先を引き継がずに開き直す。
		if (next.storageScope !== storageScope) {
			location.reload();
			return null;
		}

		settings = next;
		return next.url;
	};

	const connection = new Connection(findUrl, {
		onOpen: () => {
			if (host && settings) {
				host.run("ruvo_connected", settings.token);
			}
		},
		onMessage: (text) => {
			// 診断が届いているかもしれないので、消すのは先に行う。
			if (hasNotice) {
				hasNotice = false;
				showDiagnostic(null);
			}

			host?.run("ruvo_message", text);
		},
		onClose: (failures) => {
			if (failures === FAILURES_BEFORE_NOTICE) {
				hasNotice = true;
				showDiagnostic((navigator.language.startsWith("ja") ? "開発サーバーにつながりません。`ruvo dev web` が動いているか確認してください。" : "Cannot connect to the development server. Check that `ruvo dev web` is running."));
			}
		},
	});

	/** @type {Set<number>} 表示の完了通知を待っている描画。 */
	const notices = new Set();

	openPath();
	host = await mount("", {
		module,
		/** 開発用の wasm にだけ送信とモジュールの評価を提供する。 */
		imports(engine) {
			return {
				...createMediaImports(engine),
				send(text, length) {
					const message = engine.memory.readString(text, length);
					const event = JSON.parse(message);

					if (event.type === "applied") {
						pending = event.rev;
					}

					connection.send(message);
				},
				js_eval(name, nameLength, code, codeLength) {
					const file = engine.memory.readString(name, nameLength);
					const source = engine.memory.readString(code, codeLength);

					return engine.runScript(file, () => {
						evaluate(file, source);
						return "";
					});
				},
			};
		},
		/** 描画の次の表示機会に完了を伝える。 */
		afterFrame() {
			if (pending === null) {
				return;
			}

			const rev = pending;

			pending = null;
			const notice = requestAnimationFrame(() => {
				notices.delete(notice);
				connection.send(JSON.stringify({ type: "presented", rev }));
			});

			notices.add(notice);
		},
	}, () => {
		if (host) {
			connection.connect();
		}
	});

	if (host) {
		host.signal.addEventListener("abort", () => {
			connection.stop();

			for (const notice of notices) {
				cancelAnimationFrame(notice);
			}

			notices.clear();
		}, { once: true });

		// 同じポートを別のプロジェクトに再利用しても、以前の設定を引き継がない。
		if (storageScope) {
			/** @type {any} */ (globalThis).__ruvo.storageScope = storageScope;
		}

		connection.connect();
	}
}

start().catch((error) => {
	console.error(error);
	showDiagnostic(String(error));
});
