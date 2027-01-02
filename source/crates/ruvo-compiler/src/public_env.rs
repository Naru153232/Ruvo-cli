//! アプリ用に登録した設定。参照した名前の値だけを文字列に置き換える。
//!
//! 値の読み込み元は呼び出し側が決める。ここは名前の規則と、置き換える一覧だけを持つ。

use std::collections::BTreeMap;

/// 使える名前と値。値がどこにも書かれていない名前は `None`。
pub type PublicEnv = BTreeMap<String, Option<String>>;

/// 公開する名前に必ず付ける接頭辞。
pub const PUBLIC_PREFIX: &str = "RUVO_PUBLIC_";

/// 秘密の値だと分かる名前。名前の検査だけでは、値が安全かどうかは分からない。
const SECRET_WORDS: [&str; 7] = [
	"PRIVATE_KEY",
	"SECRET",
	"PASSWORD",
	"PASSWD",
	"ACCESS_TOKEN",
	"REFRESH_TOKEN",
	"CREDENTIAL",
];

/// publicEnv に書ける名前かを調べる。
pub fn check_public_name(name: &str) -> Result<(), String> {
	let valid = name.len() <= 100
		&& name.strip_prefix(PUBLIC_PREFIX).is_some_and(|rest| {
			!rest.is_empty()
				&& rest
					.bytes()
					.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
		});

	if !valid {
		return Err(
			"publicEnv names must start with RUVO_PUBLIC_ and use A to Z, 0 to 9 or _".to_owned(),
		);
	}

	if SECRET_WORDS.iter().any(|word| name.contains(word)) {
		return Err(format!(
			"{name} looks like the name of a secret. Anyone who has the app can read publicEnv values"
		));
	}

	Ok(())
}

/// secretEnv に書ける名前かを調べる。
///
/// `RUVO_` で始まる名前は、署名の合言葉などの CLI の設定と publicEnv が使うので入れない。
pub fn check_secret_name(name: &str) -> Result<(), String> {
	let valid = name.len() <= 100
		&& name.starts_with(|c: char| c.is_ascii_uppercase())
		&& name
			.bytes()
			.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
		&& !name.starts_with("RUVO_");

	if !valid {
		return Err(
			"secretEnv names must start with A to Z, use A to Z, 0 to 9 or _, and not start with RUVO_"
				.to_owned(),
		);
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::Compiler;
	use std::fs;

	/// 架空の公開値。
	fn env() -> PublicEnv {
		PublicEnv::from([
			(
				"RUVO_PUBLIC_API_URL".to_owned(),
				Some("https://api.example.invalid/\"a\"\u{2028}".to_owned()),
			),
			("RUVO_PUBLIC_EMPTY".to_owned(), Some(String::new())),
			("RUVO_PUBLIC_MISSING".to_owned(), None),
			(
				"RUVO_PUBLIC_UNUSED".to_owned(),
				Some("unused-marker".to_owned()),
			),
		])
	}

	/// `source` を入口にして変換し、入口のコードか最初の診断を返す。
	fn build(root: &std::path::Path, env: PublicEnv, source: &str) -> Result<String, String> {
		fs::write(root.join("app.ts"), source).unwrap();

		Compiler::new(root, "app.ts")
			.with_public_env(env)
			.with_cache(root.join("cache"))
			.build_all()
			.map(|update| update.modules.iter().map(|m| m.code.clone()).collect())
			.map_err(|errors| errors.0[0].message.clone())
	}

	#[test]
	fn replaces_only_direct_references() {
		let dir = tempfile::tempdir().unwrap();
		let source = "const url: string = import.meta.env.RUVO_PUBLIC_API_URL!;
			export default () => url + import.meta.env.RUVO_PUBLIC_EMPTY;";
		let code = build(dir.path(), env(), source).unwrap();

		assert!(code.contains("https://api.example.invalid/"), "{code}");
		assert!(!code.contains("import.meta") && !code.contains("unused-marker"));

		for source in [
			"export default () => import.meta.env;",
			"export default () => import.meta.url;",
			"export default () => import.meta.env['RUVO_PUBLIC_API_URL'];",
			"const { RUVO_PUBLIC_API_URL } = import.meta.env; export default () => RUVO_PUBLIC_API_URL;",
			"export default () => Object.keys(import.meta.env);",
			"export default () => { import.meta.env.RUVO_PUBLIC_API_URL = 'x'; };",
		] {
			let error = build(dir.path(), env(), source).unwrap_err();

			assert!(error.contains("import.meta"), "{source}: {error}");
		}

		for (name, expected) in [
			("RUVO_PUBLIC_OTHER", "is not listed in publicEnv"),
			("RUVO_PUBLIC_MISSING", "has no value"),
		] {
			let source = format!("export default () => import.meta.env.{name};");
			let error = build(dir.path(), env(), &source).unwrap_err();

			assert!(error.contains(expected), "{error}");
		}
	}

	/// 依存パッケージの `import.meta.env` には、公開値を渡さない。
	#[test]
	fn packages_cannot_read_values() {
		let dir = tempfile::tempdir().unwrap();
		let package = dir.path().join("node_modules/dep");

		fs::create_dir_all(&package).unwrap();
		fs::write(
			package.join("package.json"),
			r#"{"name":"dep","main":"index.js"}"#,
		)
		.unwrap();
		fs::write(
			package.join("index.js"),
			"export const url = import.meta.env.RUVO_PUBLIC_API_URL;",
		)
		.unwrap();
		let source = "import { url } from 'dep'; export default () => url;";

		let code = build(dir.path(), env(), source).unwrap();

		assert!(!code.contains("api.example.invalid"), "{code}");
	}

	/// 値を変えた後は、保存した変換結果を使わない。
	#[test]
	fn cache_does_not_keep_values() {
		let dir = tempfile::tempdir().unwrap();
		let source = "export default () => import.meta.env.RUVO_PUBLIC_API_URL;";
		let value = |text: &str| {
			PublicEnv::from([("RUVO_PUBLIC_API_URL".to_owned(), Some(text.to_owned()))])
		};

		assert!(
			build(dir.path(), value("first-value"), source)
				.unwrap()
				.contains("first-value")
		);
		let second = build(dir.path(), value("second-value"), source).unwrap();

		assert!(second.contains("second-value") && !second.contains("first-value"));

		for entry in fs::read_dir(dir.path().join("cache")).into_iter().flatten() {
			let saved = fs::read(entry.unwrap().path()).unwrap();

			assert!(!String::from_utf8_lossy(&saved).contains("-value"));
		}
	}

	/// 同じコンパイラに値を設定し直せば、ソースを編集しなくても参照箇所だけを更新する。
	#[test]
	fn changing_public_env_invalidates_embedded_values() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let entry = "import {label} from './label'; console.log(label);";

		fs::write(root.join("app.ts"), entry).unwrap();

		for body in [
			"export const label = import.meta.env.RUVO_PUBLIC_LABEL;",
			"import {RUVO_PUBLIC_LABEL} from 'ruvo/env'; export const label = RUVO_PUBLIC_LABEL;",
		] {
			fs::write(root.join("label.ts"), body).unwrap();
			let value = |text: &str| {
				PublicEnv::from([("RUVO_PUBLIC_LABEL".to_owned(), Some(text.to_owned()))])
			};
			let mut compiler = Compiler::new(root, "app.ts").with_public_env(value("first"));

			compiler.build_all().unwrap();
			compiler = compiler.with_public_env(value("second"));
			let update = compiler.apply_changes(&[]).unwrap();

			assert_eq!(update.modules.len(), 1);
			assert_eq!(update.modules[0].id, "label.ts");
			assert!(update.modules[0].code.contains("second"));
			compiler = compiler.with_public_env(PublicEnv::new());
			assert!(compiler.apply_changes(&[]).is_err());
		}
	}

	/// 利用できる公開名と、秘密値を示す名前を区別する。
	#[test]
	fn names() {
		assert!(check_public_name("RUVO_PUBLIC_API_URL").is_ok());

		for name in [
			"API_URL",
			"RUVO_PUBLIC_",
			"RUVO_PUBLIC_api",
			"RUVO_PUBLIC_CLIENT_SECRET",
			"RUVO_PUBLIC_DB_PASSWORD",
			"RUVO_PUBLIC_ACCESS_TOKEN",
			"RUVO_PUBLIC_PRIVATE_KEY",
		] {
			assert!(check_public_name(name).is_err(), "{name}");
		}
	}
}
