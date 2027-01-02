//! JSON ファイルを、内容を default export するモジュールに変換する。

use crate::script::Script;
use crate::{Diagnostic, diagnostics, module};

/// JSON の id かどうか。
pub(crate) fn is_json(id: &str) -> bool {
	id.ends_with(".json")
}

/// `source` を検査して、実行時に `JSON.parse` するモジュールにする。
/// リテラルとして埋め込むと `__proto__` キーの意味が変わるため、文字列で渡す。
pub(crate) fn compile(id: &str, source: &str) -> Result<Script, Vec<Diagnostic>> {
	let text = source.strip_prefix('\u{feff}').unwrap_or(source);

	if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(text) {
		return Err(vec![Diagnostic {
			line: Some(error.line() as u32),
			column: Some(error.column().max(1) as u32),
			..diagnostics::whole_file(id, error.to_string())
		}]);
	}

	let code = format!("export default JSON.parse({});\n", module::quote(text));

	let mut code = module::to_function_body(&code);

	// パッケージには、`import { version } from "./package.json"` のように読むものがある。
	if crate::barrel::is_package(id) {
		let data = format!("JSON.parse({})", module::quote(text));

		code.push_str(&format!("__exportStar(Object({data}));\n"));
	}

	Ok(Script {
		uses_public_env: false,
		code,
		ui: None,
		widgets: Vec::new(),
		map: None,
		imports: Vec::new(),
		unsplit: Vec::new(),
	})
}
