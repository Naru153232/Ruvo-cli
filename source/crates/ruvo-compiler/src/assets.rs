//! 画像、フォント、音声、動画、PDF の import を、id を表すモジュールと中身の asset に分ける。

use std::fs;
use std::path::Path;

use ruvo_protocol::{ASSET_PREFIX, Asset};

use crate::script::Script;
use crate::{Diagnostic, diagnostics, module};

/// asset として送る拡張子。大文字小文字は区別しない。
const EXTENSIONS: [&str; 15] = [
	"png", "jpg", "jpeg", "webp", "gif", "svg", "ttf", "otf", "ttc", "mp3", "m4a", "aac", "wav",
	"mp4", "pdf",
];

/// import しなくてもアプリに入れるフォントの置き場所。
const FONT_FOLDER: &str = "fonts";

/// 1 ファイルの上限。更新は 1 つの WebSocket フレームで送るため。
const LIMIT: u64 = 8 * 1024 * 1024;

/// フォントの上限。日本語などの字の多いフォントは 8 MiB を超える。
const FONT_LIMIT: u64 = 32 * 1024 * 1024;

/// asset の id かどうか。
pub(crate) fn is_asset(id: &str) -> bool {
	id.rsplit_once('.').is_some_and(|(_, extension)| {
		EXTENSIONS
			.iter()
			.any(|known| extension.eq_ignore_ascii_case(known))
	})
}

/// アプリに入れられる書体のファイルかどうか。
pub(crate) fn is_font(id: &str) -> bool {
	has_extension(id, &["ttf", "otf", "ttc"])
}

/// 拡張子が `known` のどれかかを返す。
fn has_extension(id: &str, known: &[&str]) -> bool {
	id.rsplit_once('.').is_some_and(|(_, extension)| {
		known
			.iter()
			.any(|known| extension.eq_ignore_ascii_case(known))
	})
}

/// `fonts/` 以下の書体のファイルを、順序を決めて返す。未対応の WOFF も知らせるために含める。
pub(crate) fn fonts(root: &Path) -> Vec<String> {
	let mut found = Vec::new();
	let mut folders = vec![FONT_FOLDER.to_owned()];

	while let Some(folder) = folders.pop() {
		let Ok(entries) = fs::read_dir(root.join(&folder)) else {
			continue;
		};

		for entry in entries.flatten() {
			let Ok(name) = entry.file_name().into_string() else {
				continue;
			};

			if name.starts_with('.') {
				continue;
			}

			let id = format!("{folder}/{name}");

			// リンク先のフォルダーには入らない。循環を避ける。
			if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
				folders.push(id);
			} else if is_font(&id) || has_extension(&id, &["woff", "woff2"]) {
				found.push(id);
			}
		}
	}

	found.sort();
	found
}

/// ファイルを読んで、送る asset を作る。
pub(crate) fn read(root: &Path, id: &str) -> Result<Asset, Diagnostic> {
	let path = root.join(id);
	let cannot = |e: std::io::Error| diagnostics::whole_file(id, format!("cannot read: {e}"));

	let (limit, message) = if is_font(id) {
		(FONT_LIMIT, "fonts larger than 32 MiB are not supported")
	} else {
		(LIMIT, "assets larger than 8 MiB are not supported")
	};

	if fs::metadata(&path).map_err(cannot)?.len() > limit {
		return Err(diagnostics::whole_file(id, message));
	}

	Ok(Asset {
		id: id.to_string(),
		data: fs::read(&path).map_err(cannot)?,
	})
}

/// `import` した値になる文字列を default export するモジュール。
pub(crate) fn script(id: &str) -> Script {
	let value = module::quote(&format!("{ASSET_PREFIX}{id}"));

	Script {
		uses_public_env: false,
		code: module::to_function_body(&format!("export default {value};\n")),
		ui: None,
		widgets: Vec::new(),
		map: None,
		imports: Vec::new(),
		unsplit: Vec::new(),
	}
}
