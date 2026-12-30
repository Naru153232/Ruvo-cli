//! import の指定子とファイルのパスを id に解決する。

use std::path::{Component, Path, PathBuf};

use oxc::span::{SourceType, UnknownExtension};

use crate::assets::is_asset;
use crate::{native_code, packages};

/// SDK が提供する組み込みモジュールかを判定する。
pub(crate) fn is_sdk(name: &str) -> bool {
	crate::SDK_SOURCES.iter().any(|(id, _, _)| *id == name)
}

/// npm の部品が読む UI ライブラリの名前と、同じ機能を用意した SDK のモジュール。
/// 本物が node_modules にあっても使わない。画面の作り方が違い、Ruvo では描けないため。
const COMPATIBLE: [(&str, &str); 18] = [
	("react", "ruvo/react"),
	("react/jsx-runtime", "ruvo/jsx-runtime"),
	("react/jsx-dev-runtime", "ruvo/react"),
	("preact", "ruvo/react"),
	("preact/hooks", "ruvo/react"),
	("preact/compat", "ruvo/react"),
	("preact/jsx-runtime", "ruvo/jsx-runtime"),
	("solid-js", "ruvo/solid"),
	("solid-js/web", "ruvo/solid"),
	("solid-js/jsx-runtime", "ruvo/jsx-runtime"),
	("solid-js/store", "ruvo/solid-store"),
	("react-native", "ruvo/react-native"),
	("react-native-web", "ruvo/react-native"),
	("react-native-safe-area-context", "ruvo/compat-safe-area"),
	("react-native-svg", "ruvo/compat-svg"),
	(
		"@react-native-async-storage/async-storage",
		"ruvo/compat-async-storage",
	),
	("expo-linear-gradient", "ruvo/compat-linear-gradient"),
	(
		"react-native-linear-gradient",
		"ruvo/compat-linear-gradient",
	),
];

/// 大きなファイルのうち、使う公開名だけを取り出したモジュールの id に付ける印。
/// 例: `node_modules/react-icons/fa/index.mjs?export=FaBeer`。
pub(crate) const PART: &str = "?export=";

/// id が指す実際のファイル。
pub(crate) fn file_of(id: &str) -> &str {
	id.split_once(PART).map_or(id, |(file, _)| file)
}

/// 拡張子を書いて import できる、スクリプトと CSS 以外のファイル。
const DATA: &str = ".json";

const SCRIPTS: [&str; 4] = ["tsx", "ts", "jsx", "js"];

/// ファイルの構文の種類。React Native 向けのパッケージは `.js` にも JSX を書くので、
/// JavaScript はどれも JSX を読めるようにする。
pub(crate) fn source_type(id: &str) -> Result<SourceType, UnknownExtension> {
	let source_type = SourceType::from_path(file_of(id))?.with_module(true);

	Ok(if source_type.is_javascript() {
		source_type.with_jsx(true)
	} else {
		source_type
	})
}

/// CSS の id かどうか。
pub(crate) fn is_css(id: &str) -> bool {
	id.ends_with(".css")
}

/// `importer` に書かれた指定子を id にする。
pub(crate) fn resolve(root: &Path, importer: &str, specifier: &str) -> Result<String, String> {
	if is_sdk(specifier) || crate::builtins::is_builtin(specifier) {
		return Ok(specifier.to_string());
	}

	if let Some((_, module)) = COMPATIBLE.iter().find(|(name, _)| *name == specifier) {
		return Ok((*module).to_string());
	}

	if !(specifier.starts_with("./")
		|| specifier.starts_with("../")
		|| specifier == "."
		|| specifier == "..")
	{
		// `package.json` の `imports` に書いた、パッケージの中だけの名前。
		if specifier.starts_with('#') {
			return packages::internal(root, importer, specifier).and_then(supported_or_builtin);
		}

		// React Native の内部のファイルは Flow で書かれた実装で、Ruvo では使えない。
		if specifier.starts_with("react-native/") {
			return Err(format!(
				"cannot import \"{specifier}\": React Native internals and native modules are not available in Ruvo. Import from \"react-native\" instead"
			));
		}

		if specifier.starts_with('/') {
			return Err(format!(
				"cannot import \"{specifier}\": this form is not supported"
			));
		}

		if !crate::barrel::is_package(importer) {
			return packages::resolve(root, importer, specifier)
				.or_else(|error| {
					crate::builtins::provided(specifier)
						.map(str::to_string)
						.ok_or(error)
				})
				.and_then(supported_or_builtin);
		}

		if let Some(replaced) = packages::replaced(root, importer, specifier) {
			return Ok(replaced);
		}

		// 同じ名前のパッケージが入っていれば、Node.js の代わりより優先する。
		return packages::resolve(root, importer, specifier)
			.or_else(|error| {
				crate::builtins::substitute(specifier)
					.map(str::to_string)
					.ok_or(error)
			})
			.and_then(supported_or_builtin);
	}

	let folder = importer.rsplit_once('/').map_or("", |(folder, _)| folder);
	let base = join(folder, specifier)
		.ok_or_else(|| format!("\"{specifier}\" points outside the project"))?;

	let variant = crate::barrel::is_package(importer)
		.then(|| packages::platform(root, &base))
		.flatten();

	if let Some(found) = variant.or_else(|| probe(root, &base)) {
		if crate::barrel::is_package(importer)
			&& let Some(replaced) = packages::replaced(root, importer, &found)
		{
			return Ok(replaced);
		}

		return supported(found);
	}

	native_code::probe(root, &base).ok_or_else(|| format!("cannot find \"{specifier}\""))
}

/// `base` に `path` をつなぐ。プロジェクトの外に出るなら None。
pub(crate) fn join(base: &str, path: &str) -> Option<String> {
	let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();

	for part in path.split('/') {
		match part {
			"" | "." => {}
			".." => {
				parts.pop()?;
			}
			name => parts.push(name),
		}
	}

	Some(parts.join("/"))
}

/// `base` そのもの、拡張子を補ったもの、ディレクトリの index の順に、あるファイルを返す。
pub(crate) fn probe(root: &Path, base: &str) -> Option<String> {
	let mut candidates = vec![base.to_string()];

	candidates.extend(SCRIPTS.iter().map(|ext| format!("{base}.{ext}")));

	// TypeScript では `a.ts` を `./a.js` と書くことがある。
	if let Some(stem) = base.strip_suffix(".js") {
		candidates.extend([format!("{stem}.ts"), format!("{stem}.tsx")]);
	}

	let index = if base.is_empty() {
		"index".to_string()
	} else {
		format!("{base}/index")
	};

	candidates.extend(SCRIPTS.iter().map(|ext| format!("{index}.{ext}")));
	candidates.into_iter().find(|id| root.join(id).is_file())
}

/// 用意した代わりのモジュールか、import できる種類のファイルかを調べる。
fn supported_or_builtin(id: String) -> Result<String, String> {
	if crate::builtins::is_builtin(&id) || is_sdk(&id) {
		Ok(id)
	} else {
		supported(id)
	}
}

/// import できる種類のファイルかを調べる。
fn supported(id: String) -> Result<String, String> {
	let script = ["mjs", "cjs"]
		.iter()
		.chain(SCRIPTS.iter())
		.any(|ext| id.ends_with(&format!(".{ext}")));

	if script || is_css(&id) || is_asset(&id) || id.ends_with(DATA) {
		Ok(id)
	} else if native_code::is_native(&id) {
		Err(format!("Import native code \"{id}\" without an extension"))
	} else {
		Err(format!(
			"cannot import \"{id}\": only scripts, CSS, JSON, images and fonts are supported"
		))
	}
}

/// パスの実体の場所。シンボリックリンク(macOS の /tmp や import した別名)を解決する。
/// ファイルは既に無いことがあるので、存在する部分だけを解決する。
pub(crate) fn real_path(root: &Path, path: &Path) -> Option<PathBuf> {
	let absolute = root.join(path);
	let mut existing = absolute.as_path();
	let mut missing = Vec::new();
	let real = loop {
		if let Ok(real) = existing.canonicalize() {
			break real;
		}

		missing.push(existing.file_name()?);
		existing = existing.parent()?;
	};

	Some(missing.iter().rev().fold(real, |mut path, name| {
		path.push(name);
		path
	}))
}

/// 入口と依存の両方で、正規化した実体がルート内の通常ファイルかを調べる。
/// キャッシュ済みでも、保存操作でリンクに差し替わる可能性がある。
pub(crate) fn local_file(root: &Path, id: &str) -> Result<PathBuf, String> {
	let relative = Path::new(file_of(id));

	if id.contains('\\')
		|| relative
			.components()
			.any(|c| !matches!(c, Component::Normal(_)))
	{
		return Err("Specify a relative path inside the project".into());
	}

	// `.env.json` のような隠しファイルは、import しても配布物に入れない。
	if relative
		.file_name()
		.is_some_and(|name| name.to_string_lossy().starts_with('.'))
	{
		return Err("Files whose names start with a dot cannot be imported".into());
	}

	let path = root
		.join(relative)
		.canonicalize()
		.map_err(|e| format!("Cannot check the file ({e})"))?;

	if !path.starts_with(root) || !path.is_file() {
		return Err("Files and directories outside the project cannot be loaded".into());
	}

	Ok(path)
}

/// エントリにはスクリプトだけを許可する。スタイルは import を通して読み込む。
pub(crate) fn is_script(id: &str) -> bool {
	id.rsplit_once('.')
		.is_some_and(|(_, ext)| SCRIPTS.contains(&ext))
}

#[cfg(test)]
mod dot_file_tests {
	use super::local_file;
	use std::fs;

	/// 架空の内容の隠しファイルは、プロジェクト内にあっても読み込まない。
	#[test]
	fn refuses_dot_files() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path().canonicalize().unwrap();

		fs::write(root.join(".env.json"), "{}").unwrap();
		fs::write(root.join("shown.json"), "{}").unwrap();

		assert!(local_file(&root, ".env.json").is_err());
		assert!(local_file(&root, "shown.json").is_ok());
	}
}
