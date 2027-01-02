//! 実行時に表示する文を、ID で引いて端末の言語にする。
//!
//! 主な機能
//! - `msg!("id")` は今の言語の文を、`msg!("id", 値…)` は `{}` に値を入れた文を返す
//! - 言語はホストが `set_language` で伝える。伝える前は環境変数から決める
//! - 日本語の端末には日本語、ほかの端末には英語を出す。CLI の表示の訳は別の仕組み

use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};

const UNSET: u8 = 0;
const ENGLISH: u8 = 1;
const JAPANESE: u8 = 2;

static LANGUAGE: AtomicU8 = AtomicU8::new(UNSET);

/// `ja-JP` や `ja_JP.UTF-8` のような言語の名前から、表示の言語を決める。
pub fn set_language(language: &str) {
	LANGUAGE.store(code(language), Ordering::Relaxed);
}

/// 今の表示が日本語かを返す。
pub fn is_japanese() -> bool {
	match LANGUAGE.load(Ordering::Relaxed) {
		UNSET => code(&environment()) == JAPANESE,
		current => current == JAPANESE,
	}
}

/// 言語の名前の先頭が `ja` なら日本語にする。
fn code(language: &str) -> u8 {
	let primary = language.split(['-', '_', '.']).next().unwrap_or_default();

	if primary.eq_ignore_ascii_case("ja") {
		JAPANESE
	} else {
		ENGLISH
	}
}

/// `RUVO_LANG` と、端末の言語の環境変数のうち、最初に値があるもの。
fn environment() -> String {
	["RUVO_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]
		.iter()
		.filter_map(|name| std::env::var(name).ok())
		.find(|value| !value.is_empty())
		.unwrap_or_default()
}

/// `id` の文を返す。知らない ID は ID をそのまま返す。
pub fn text(id: &'static str) -> &'static str {
	match MESSAGES.binary_search_by_key(&id, |entry| entry.0) {
		Ok(index) if is_japanese() => MESSAGES[index].2,
		Ok(index) => MESSAGES[index].1,
		Err(_) => id,
	}
}

/// `id` の文の `{}` に、順に値を入れる。
pub fn format(id: &'static str, values: &[&dyn Display]) -> String {
	let mut parts = text(id).split("{}");
	let mut result = parts.next().unwrap_or_default().to_owned();
	let mut values = values.iter();

	for part in parts {
		if let Some(value) = values.next() {
			result.push_str(&value.to_string());
		}

		result.push_str(part);
	}

	result
}

/// 表示する文を ID で引く。
#[macro_export]
macro_rules! msg {
	($id:literal) => {
		$crate::message::text($id)
	};
	($id:literal, $($value:expr),+ $(,)?) => {
		$crate::message::format($id, &[$(&$value as &dyn ::std::fmt::Display),+])
	};
}

/// ID、英語、日本語。`binary_search` で引くので ID の順に並べる。
pub const MESSAGES: &[(&str, &str, &str)] = &[
	(
		"a11y.build",
		"Cannot build the accessibility information. {}",
		"読み上げ情報を作れません。{}",
	),
	(
		"app.assets_read",
		"Cannot read the app assets. {}",
		"アプリの素材を読めません。{}",
	),
	(
		"app.bad_encoding",
		"application.js has an invalid text encoding",
		"application.js の文字コードが不正です",
	),
	(
		"app.bundle_once",
		"The bundled files can be loaded only once",
		"同梱ファイルは一度しか読み込めません",
	),
	(
		"app.bundle_read",
		"Cannot load the bundled files. {}",
		"同梱ファイルを読み込めません。{}",
	),
	(
		"app.bundle_read_colon",
		"Cannot load the bundled files: {}",
		"同梱ファイルを読み込めません: {}",
	),
	(
		"app.bundled_only",
		"Only the bundled app can run",
		"同梱したアプリのみ実行できます",
	),
	(
		"app.failed",
		"The app raised an error",
		"アプリでエラーが起きました",
	),
	(
		"app.no_resource",
		"{} is missing from application.json",
		"application.json に {} がありません",
	),
	(
		"app.no_resources",
		"The app resources are missing",
		"アプリのリソースがありません",
	),
	(
		"app.start",
		"Cannot start the app: {}",
		"アプリを起動できません: {}",
	),
	(
		"build.ios_only",
		"Build ruvo-shell-ios for iOS. See README.md",
		"ruvo-shell-ios は iOS 向けにビルドしてください。詳しくは README.md を参照",
	),
	(
		"build.linux_only",
		"Build ruvo-shell-linux for Linux. See README.md",
		"ruvo-shell-linux は Linux 向けにビルドしてください。詳しくは README.md を参照",
	),
	(
		"build.macos_only",
		"Build ruvo-shell-macos for macOS. See README.md",
		"ruvo-shell-macos は macOS 向けにビルドしてください。詳しくは README.md を参照",
	),
	(
		"build.require_unresolved",
		"require({}) cannot be resolved. Pass a string literal to require",
		"require({}) を解決できません。require には文字列をそのまま書いてください",
	),
	("camera.cancel", "Cancel", "キャンセル"),
	("camera.shoot", "Capture", "撮影"),
	(
		"clipboard.use",
		"Cannot use the clipboard: {}",
		"クリップボードを使えません: {}",
	),
	(
		"clipboard.write",
		"Cannot write to the clipboard: {}",
		"クリップボードに書けません: {}",
	),
	(
		"dev.bad_message",
		"Cannot read a message from the development server: {}",
		"開発サーバーのメッセージを読めません: {}",
	),
	(
		"dev.bad_response",
		"Cannot read the development server response. {}",
		"開発サーバーの応答を読み取れません。{}",
	),
	(
		"dev.bad_response_web",
		"Cannot read the development server response: {}",
		"開発サーバーの応答を読めません: {}",
	),
	(
		"dev.config_android",
		"Cannot read the development server settings.\nStart the app again with ruvo dev android",
		"開発サーバーの接続設定を読めません。\nruvo dev android から起動し直してください",
	),
	(
		"dev.connected",
		"Connected to the development server",
		"開発サーバーに接続しました",
	),
	(
		"dev.connecting",
		"Connecting to the development server…",
		"開発サーバーに接続しています…",
	),
	(
		"dev.disconnected",
		"Disconnected from the development server: {}",
		"開発サーバーと切れました: {}",
	),
	(
		"dev.lost",
		"Lost the connection to the development server: {}",
		"開発サーバーとの接続が切れました: {}",
	),
	(
		"dev.not_found",
		"The server was not found",
		"接続先が見つかりません",
	),
	(
		"dev.not_local",
		"Only an address of this device is allowed",
		"接続先に指定できるのは、この端末自身のアドレスだけです",
	),
	(
		"dev.retrying",
		"Cannot connect to the development server. Waiting to reconnect…",
		"開発サーバーに接続できません。再接続を待っています…",
	),
	(
		"dev.server_missing",
		"No development server address. Start the app with ruvo dev",
		"開発サーバーの接続先がありません。ruvo dev から起動してください",
	),
	(
		"dev.server_missing_android",
		"No development server address.\nStart the app with ruvo dev android",
		"開発サーバーの接続先がありません。\nruvo dev android から起動してください",
	),
	(
		"dev.url_invalid",
		"The address must look like ws://127.0.0.1:PORT",
		"接続先は ws://127.0.0.1:ポート の形で指定してください",
	),
	(
		"dev.waiting",
		"Waiting for the first screen…",
		"最初の画面を待っています…",
	),
	(
		"dev.waiting_android",
		"Waiting for the first screen…\nErrors are shown in the terminal",
		"最初の画面を待っています…\nエラーはターミナルに表示されます",
	),
	(
		"dev.waiting_ios",
		"Waiting for the first screen…\nAny errors are shown in the terminal",
		"最初の画面を待っています…\nエラーがあればターミナルに表示されます",
	),
	("diagnostic.copy", "Copy", "コピー"),
	("diagnostic.dismiss", "Dismiss", "閉じる"),
	("diagnostic.reload", "Reload", "再読み込み"),
	("diagnostic.title", "Error", "エラー"),
	(
		"engine.event_ignored",
		"Ignored an event that arrived while the engine was busy",
		"Engine の処理中に届いたイベントを無視しました",
	),
	(
		"engine.start",
		"Cannot start the engine: {}",
		"Engineを起動できません: {}",
	),
	(
		"engine.start_internal",
		"An internal error occurred while starting the engine",
		"Engineの起動中に内部エラーが起きました",
	),
	(
		"engine.start_web",
		"Cannot start the engine: {}",
		"Engine を開始できません: {}",
	),
	(
		"engine.stopped",
		"The engine stopped. Please reload.\n{}",
		"Engine が停止しました。再読み込みしてください。\n{}",
	),
	("error.internal", "Internal error: {}", "内部エラー: {}"),
	("error.unknown", "Unknown error", "不明なエラー"),
	(
		"font.browser",
		"The browser cannot read this font",
		"ブラウザがこのフォントを読めません",
	),
	(
		"font.faces",
		"The number of faces must be between 1 and {}",
		"書体の数が 1 から {} の範囲にありません",
	),
	(
		"font.no_name",
		"The font has no family name",
		"書体の名前がありません",
	),
	(
		"font.split",
		"Splitting into faces exceeds {} bytes",
		"書体ごとに分けると {} バイトを超えます",
	),
	(
		"font.table",
		"The font table {} is broken",
		"フォントの表 {} が壊れています",
	),
	(
		"font.unreadable",
		"Cannot read the file as a font",
		"フォントとして読めません",
	),
	(
		"headless.argument",
		"Unknown argument: {}",
		"知らない引数です: {}",
	),
	(
		"headless.coordinate",
		"Coordinates must be finite numbers",
		"座標は有限の数値で指定してください",
	),
	(
		"headless.disabled",
		"Cannot operate the button \"{}\"",
		"ボタン「{}」を操作できません",
	),
	(
		"headless.drag",
		"Specify --drag as x1,y1,x2,y2",
		"--drag は x1,y1,x2,y2 で指定してください",
	),
	(
		"headless.expected",
		"The expected text \"{}\" is not shown",
		"期待した表示「{}」がありません",
	),
	(
		"headless.many_buttons",
		"There are several buttons \"{}\". Give them different aria-label values",
		"ボタン「{}」が複数あります。aria-label を区別してください",
	),
	(
		"headless.needs_update",
		"An update is required to initialize the screen",
		"画面の初期化には update が必要です",
	),
	(
		"headless.no_button",
		"There is no button \"{}\"",
		"ボタン「{}」がありません",
	),
	(
		"headless.no_value",
		"{} needs a value",
		"{} の値がありません",
	),
	(
		"headless.selected",
		"The selected text was \"{}\"",
		"選択した文字が「{}」でした",
	),
	(
		"headless.size_form",
		"Specify the screen size like 800x600",
		"画面サイズは 800x600 の形で指定してください",
	),
	(
		"headless.size_range",
		"Each side must be 1 to 8192, the scale 0.1 to 8, and the total at most 16777216 pixels",
		"画面の各辺は 1 〜 8192、倍率は 0.1 〜 8、総画素数は 16777216 以下にしてください",
	),
	(
		"headless.tap",
		"Specify --tap as x,y",
		"--tap は x,y で指定してください",
	),
	(
		"headless.update",
		"Cannot read the update: {}",
		"更新を読めません: {}",
	),
	(
		"image.color",
		"Unsupported color format: {}",
		"未対応の色の形式です: {}",
	),
	(
		"image.decode",
		"Cannot decode the image",
		"画像を展開できません",
	),
	(
		"image.decode_colon",
		"Cannot decode the image: {}",
		"画像を展開できません: {}",
	),
	(
		"image.format",
		"Cannot read the image format",
		"画像の形式を読めません",
	),
	(
		"image.only_import",
		"{} can show only imported images",
		"{} では、import した画像だけを表示できます",
	),
	(
		"image.only_import_android",
		"Android can show only imported images",
		"Android で表示できるのは import した画像だけです",
	),
	(
		"image.only_import_macos",
		"macOS can show only imported images",
		"macOS では、import した画像だけを表示できます",
	),
	(
		"image.pass",
		"Cannot pass the image to the renderer",
		"画像を描画側に渡せません",
	),
	(
		"image.pixels",
		"The pixel count does not match the image size",
		"画素の数が画像の大きさと合いません",
	),
	(
		"image.size_range",
		"The image size is out of range",
		"画像の大きさが範囲の外です",
	),
	(
		"image.too_large",
		"The image is too large",
		"画像が大きすぎます",
	),
	(
		"image.use_import",
		"{}: import the image to use it",
		"{}: 画像は import して使ってください",
	),
	(
		"java.call",
		"A Java call failed: {}",
		"Java の呼び出しに失敗しました: {}",
	),
	(
		"js.context",
		"Cannot create the JavaScriptCore context",
		"JavaScriptCore の実行環境を作れません",
	),
	(
		"js.host_missing",
		"The shared JS (__ruvoHost) is not loaded",
		"共通の JS (__ruvoHost) が読み込まれていません",
	),
	(
		"js.invalid_importer",
		"The importing module is no longer valid: {}",
		"呼び出し元のモジュールは無効です: {}",
	),
	(
		"js.log_truncated",
		"{}… ({} more characters omitted)",
		"{}…（残り {} 文字を省略）",
	),
	(
		"js.logs_dropped",
		"Too many logs; some were omitted",
		"ログが多すぎるため、一部を省略しました",
	),
	(
		"js.memory_limit",
		"JavaScript exceeded its memory limit",
		"JavaScript がメモリの上限を超えました",
	),
	(
		"js.module_not_found",
		"Module not found: {}",
		"モジュールが見つかりません: {}",
	),
	(
		"js.not_function",
		"__ruvoHost.{} is not a function",
		"__ruvoHost.{} は関数ではありません",
	),
	(
		"js.null_exception",
		"JavaScript threw null. It may have reached its memory limit",
		"JavaScript が null を投げました。メモリの上限を超えた可能性があります",
	),
	(
		"js.require_unresolved",
		"require({}) cannot be resolved. Pass a string literal to require",
		"require({}) を解決できません。require には文字列をそのまま書いてください",
	),
	(
		"js.stopped",
		"JavaScript stopped. Reload the app",
		"JavaScript が停止しました。アプリを再読み込みしてください",
	),
	(
		"js.timeout",
		"JavaScript took too long and was interrupted",
		"JavaScript の処理が長すぎるため中断しました",
	),
	(
		"js.timer_function",
		"A timer needs a function",
		"タイマーには関数が必要です",
	),
	(
		"js.unreadable",
		"An unreadable exception was thrown",
		"内容を読めない例外が起きました",
	),
	(
		"loop.stopped",
		"The event loop stopped: {}",
		"イベントループが止まりました: {}",
	),
	(
		"native.load",
		"Cannot load the native code: {}",
		"ネイティブコードを読み込めません: {}",
	),
	(
		"net.start",
		"Cannot start networking: {}",
		"通信を始められません: {}",
	),
	(
		"net.start_ios",
		"Cannot start networking: {}",
		"通信を始められません: {}",
	),
	(
		"screen.connect",
		"Cannot connect to the display (WAYLAND_DISPLAY or DISPLAY is required): {}",
		"画面に接続できません（WAYLAND_DISPLAY か DISPLAY が必要です）: {}",
	),
	(
		"screen.draw",
		"Cannot draw the screen ({}x{})",
		"画面を描けません（{}x{}）",
	),
	(
		"screen.post",
		"Cannot post to the screen ({})",
		"画面に送れません（{}）",
	),
	(
		"screen.resize",
		"Cannot resize ({})",
		"大きさを変えられません（{}）",
	),
	(
		"screen.show",
		"Cannot show the screen: {}",
		"画面を表示できません: {}",
	),
	(
		"screen.show_size",
		"Cannot show the screen ({}x{})",
		"画面を表示できません（{}x{}）",
	),
	(
		"screen.show_size_error",
		"Cannot show the screen ({}x{}): {}",
		"画面を表示できません（{}x{}）: {}",
	),
	(
		"screen.show_size_named",
		"Cannot show the screen ({}x{})",
		"画面を表示できません（{}x{}）",
	),
	(
		"screen.surface",
		"Cannot use the drawing surface ({})",
		"描画面を使えません（{}）",
	),
	(
		"screen.unknown_size",
		"The screen size is not known yet",
		"画面の大きさが決まっていません",
	),
	(
		"settings.read",
		"Cannot read the desktop display settings: {}",
		"デスクトップの表示の設定を読めません: {}",
	),
	(
		"settings.watch",
		"Cannot watch the desktop settings: {}",
		"デスクトップの設定の監視を始められません: {}",
	),
	(
		"thread.main_only",
		"ruvo: must be started on the main thread",
		"ruvo: メインスレッド以外からは起動できません",
	),
	(
		"window.create",
		"Cannot create the window: {}",
		"ウィンドウを作れません: {}",
	),
	(
		"window.size",
		"Cannot read the window size",
		"ウィンドウの大きさを読めません",
	),
];

#[cfg(test)]
mod tests {
	use super::*;

	/// `binary_search` で引けるように並び、英語と日本語の値の数が同じ。
	#[test]
	fn table_is_sorted_and_placeholders_match() {
		assert!(MESSAGES.windows(2).all(|pair| pair[0].0 < pair[1].0));

		for (id, english, japanese) in MESSAGES {
			assert_eq!(
				english.matches("{}").count(),
				japanese.matches("{}").count(),
				"{id}"
			);
		}
	}

	/// ID で引いた文は、伝えた言語になる。
	#[test]
	fn language_selects_the_text() {
		set_language("ja-JP");
		assert_eq!(text("error.unknown"), "不明なエラー");
		assert_eq!(
			format("headless.no_value", &[&"--tap"]),
			"--tap の値がありません"
		);
		set_language("fr");
		assert_eq!(text("error.unknown"), "Unknown error");
	}
}
