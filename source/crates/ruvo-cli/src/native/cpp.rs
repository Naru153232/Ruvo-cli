//! アプリの C++ から、Windows と Linux のホストが読む共有ライブラリを作る。
//!
//! 主な機能
//! - import された関数を名前で呼ぶための表を、ファイルごとに作る
//! - `src` の中の補助の C++ のファイルも一緒にコンパイルする
//!
//! ヘッダー ruvo.h と C の受け口 bridge.cpp は、ruvo-desktop の cpp にある。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, absolute};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use ruvo_compiler::{
	NativeFunction, NativeLanguage, NativeShape, NativeSource, NativeType, NativeUnit,
};

use super::{NativeCode, compile, dependencies, guarded, reuse, same_file};
use crate::config::Config;

/// アプリが C++ のファイルを import しているか。
pub fn is_used(code: &NativeCode) -> bool {
	!code.sources(&[NativeLanguage::Cpp]).is_empty()
}

/// 絶対パスで `#include` する行。`\\` はエスケープと区別できないので `/` にする。
fn include(path: &Path) -> Result<String> {
	let path = absolute(path)?;
	let path = path
		.to_str()
		.context("The C++ file path is not valid UTF-8")?;
	let path = if cfg!(windows) {
		path.replace('\\', "/")
	} else {
		path.to_owned()
	};

	Ok(format!("#include \"{path}\"\n"))
}

/// 関数一つを呼ぶ、表の行。
fn entry(function: &NativeFunction) -> String {
	let name = &function.name;
	let arguments: Vec<String> = function
		.parameters
		.iter()
		.enumerate()
		.map(|(index, parameter)| {
			let kind = &parameter.source_type;

			if parameter.ts.contains("=> void") {
				format!("args.callback<std::decay_t<{kind}>>({index}, RUVO_UNIT)")
			} else {
				format!("args.read<{kind}>({index})")
			}
		})
		.collect();
	let call = format!("::{name}({})", arguments.join(", "));
	let body = match &function.result {
		Some(_) => format!("return ruvo::detail::to_json({call});"),
		None => format!("{call};\n\t\t\treturn ruvo::Json();"),
	};

	format!(
		"\t\t{{\"{name}\", []([[maybe_unused]] const ruvo::detail::Arguments& args) -> ruvo::Json \
		 {{\n\t\t\t{body}\n\t\t}}}},\n"
	)
}

/// アプリの構造体と列挙型を、JSON と変換する特殊化を作る。
///
/// 型は互いを項目に持てるので、先にすべてを宣言してから、中身を定義する。
fn converters<'a>(types: impl IntoIterator<Item = &'a NativeType>, outer: Option<&str>) -> String {
	let (declared, defined): (String, String) =
		types.into_iter().map(|item| converter(item, outer)).unzip();

	declared + &defined
}

/// 型一つの、特殊化の宣言と定義。
fn converter(item: &NativeType, outer: Option<&str>) -> (String, String) {
	// 部品の `Props` は、クラスの中に書く。
	let name = &match outer {
		Some(outer) if item.name == "Props" => format!("{outer}::Props"),
		_ => item.name.clone(),
	};
	let (from, to) = match &item.shape {
		NativeShape::Record(fields) => {
			let from: String = fields
				.iter()
				.map(|field| {
					let key = &field.name;

					format!(
						"\tresult.{key} = Convert<decltype(result.{key})>::from(value[\"{key}\"]);\n"
					)
				})
				.collect();
			let to: String = fields
				.iter()
				.map(|field| {
					let key = &field.name;

					format!("\tresult.set(\"{key}\", to_json(value.{key}));\n")
				})
				.collect();

			(
				format!("\t::{name} result{{}};\n\n{from}\treturn result;\n"),
				format!("\tJson result = Json::object();\n\n{to}\treturn result;\n"),
			)
		}
		NativeShape::Choice(names) => {
			let from: String = names
				.iter()
				.map(|key| {
					format!(
						"\tif (value.as_string() == \"{key}\") {{\n\t\treturn ::{name}::{key};\n\t}}\n"
					)
				})
				.collect();
			let to: String = names
				.iter()
				.map(|key| {
					format!(
						"\tif (value == ::{name}::{key}) {{\n\t\treturn Json(\"{key}\");\n\t}}\n"
					)
				})
				.collect();

			(
				format!("{from}\tthrow std::invalid_argument(\"{name} の値ではありません\");\n"),
				format!("{to}\treturn Json();\n"),
			)
		}
	};

	(
		format!(
			"template <>\nstruct ruvo::detail::Convert<::{name}> {{\n\
			 \tstatic ::{name} from(const Json& value);\n\
			 \tstatic Json to(const ::{name}& value);\n}};\n\n"
		),
		format!(
			"inline ::{name} ruvo::detail::Convert<::{name}>::from(const Json& value) {{\n\
			 {from}}}\n\n\
			 inline ruvo::Json ruvo::detail::Convert<::{name}>::to(const ::{name}& value) {{\n\
			 {to}}}\n\n"
		),
	)
}

/// Win32 の部品の操作を、型を消して呼ぶコードを作る。
fn view(name: &str, source: &NativeSource) -> Result<String> {
	// `Events` は値の型を TS に見せるだけで、変換しない。
	let converters = converters(
		source.types.iter().filter(|item| item.name != "Events"),
		Some(name),
	);

	Ok(format!(
		"// アプリの部品 {name} を呼ぶ。CLI が作る。\n\
		 #define RUVO_UNIT \"{name}\"\n#include <ruvo.h>\n{include}\n\
		 {converters}ruvo::detail::ViewOps ruvo_view_{name}() {{\n\
		 \treturn {{\n\
		 \t\t[]() -> void* {{ return new {name}(); }},\n\
		 \t\t[](void* view) {{ delete static_cast<{name}*>(view); }},\n\
		 \t\t[](void* view, HWND parent, int instance) -> HWND {{\n\
		 \t\t\treturn static_cast<{name}*>(view)->create(parent, ruvo::Events(\"{name}\", instance));\n\
		 \t\t}},\n\
		 \t\t[](void* view, HWND window, const ruvo::Json& props) {{\n\
		 \t\t\tstatic_cast<{name}*>(view)->update(\n\
		 \t\t\t\twindow, ruvo::detail::Convert<{name}::Props>::from(props));\n\
		 \t\t}},\n\
		 \t\t[](void* view, HWND window, UINT message, WPARAM wparam, LPARAM lparam) {{\n\
		 \t\t\tstatic_cast<{name}*>(view)->message(window, message, wparam, lparam);\n\
		 \t\t}},\n\
		 \t}};\n}}\n",
		include = include(&source.path)?
	))
}

/// 別のファイルに同じ名前の構造体や列挙型があると止める。
///
/// 型と変換の関数はライブラリ全体で一つになるので、中身が違ってもコンパイルは通り、片方だけが
/// 使われてメモリを壊すことがある。
fn check_types(units: &[(&NativeUnit, &NativeSource)]) -> Result<()> {
	let mut owners: HashMap<&str, &str> = HashMap::new();

	for (_, source) in units {
		// 部品は Windows だけに組み込む。
		if source.view && !cfg!(windows) {
			continue;
		}

		for item in &source.types {
			// 部品の `Props` と `Events` はクラスの中に書くので、重ならない。
			if source.view && matches!(item.name.as_str(), "Props" | "Events") {
				continue;
			}

			if let Some(other) = owners.insert(&item.name, &source.id) {
				ensure!(
					other == source.id,
					"{other} and {} both declare a type named {}. Use a different type name",
					source.id,
					item.name
				);
			}
		}
	}

	Ok(())
}

/// コンパイルするファイルを `folder` に作り、その名前を返す。
///
/// 同じ名前のファイルが別のフォルダーにあっても出力が重ならないように、番号を付けたファイルから
/// 元のファイルを読み込む。
fn generate(code: &NativeCode, folder: &Path) -> Result<Vec<String>> {
	let units = code.sources(&[NativeLanguage::Cpp]);

	check_types(&units)?;

	let mut files = Vec::new();
	let mut declared = String::new();
	let mut listed = String::new();
	let mut views = String::new();
	let mut save = |name: String, text: &str| -> Result<()> {
		fs::write(folder.join(&name), text)?;
		files.push(name);
		Ok(())
	};

	for (unit, source) in &units {
		let name = &unit.name;

		if source.view {
			// Win32 の部品は Windows だけに組み込む。
			if cfg!(windows) {
				save(format!("unit_{name}.cpp"), &view(name, source)?)?;
				declared.push_str(&format!("ruvo::detail::ViewOps ruvo_view_{name}();\n"));
				views.push_str(&format!("{{\"{}\", ruvo_view_{name}()}}, ", unit.module()));
			}

			continue;
		}

		let entries: String = source
			.functions
			.iter()
			.map(|function| guarded(function, entry(function)))
			.collect();
		let converters = converters(&source.types, None);
		let text = format!(
			"// アプリの {name} の関数を呼ぶ表。CLI が作る。\n\
			 #define RUVO_UNIT \"{name}\"\n#include <ruvo.h>\n{}\n\
			 {converters}ruvo::detail::Unit ruvo_unit_{name}() {{\n\
			 \treturn {{\"{}\", {{\n{entries}\t}}}};\n}}\n",
			include(&source.path)?,
			unit.module(),
		);

		save(format!("unit_{name}.cpp"), &text)?;
		declared.push_str(&format!("ruvo::detail::Unit ruvo_unit_{name}();\n"));
		listed.push_str(&format!("ruvo_unit_{name}(), "));
	}

	let helpers = code.files(NativeLanguage::Cpp).into_iter().filter(|path| {
		!units
			.iter()
			.any(|(_, source)| same_file(path, &source.path))
	});

	for (index, path) in helpers.enumerate() {
		save(format!("helper_{index}.cpp"), &include(&path)?)?;
	}

	save(
		"registry.cpp".to_owned(),
		&format!(
			"// アプリの C++ のファイルの一覧。CLI が作る。\n#include <ruvo.h>\n\n{declared}\n\
			 std::vector<ruvo::detail::Unit> ruvo::detail::units() {{\n\
			 \treturn {{{}}};\n}}\n{}",
			listed.trim_end_matches(", "),
			if cfg!(windows) {
				format!(
					"\nstd::map<std::string, ruvo::detail::ViewOps> ruvo::detail::views() {{\n\
					 \treturn {{{}}};\n}}\n",
					views.trim_end_matches(", ")
				)
			} else {
				String::new()
			}
		),
	)?;
	Ok(files)
}

/// C++ をすべてコンパイルし、`library` に置く。
pub fn build(source: &Path, code: &NativeCode, library: &Path, strip: bool) -> Result<()> {
	let work = tempfile::tempdir()?;
	let own = source.join("crates/ruvo-desktop/cpp");
	// エディターの補完にも使えるように、ヘッダーはプロジェクトの中の決まった場所に置く。
	let headers = absolute(code.root.join(".ruvo/native/include"))?;
	let output = library.file_name().context("The library has no name")?;
	let mut files = generate(code, work.path())?;

	fs::create_dir_all(&headers)?;
	fs::copy(own.join("ruvo.h"), headers.join("ruvo.h"))?;
	fs::copy(own.join("bridge.cpp"), work.path().join("bridge.cpp"))?;
	files.push("bridge.cpp".to_owned());
	// 前処理にも同じ指定を使うので、外部ライブラリの指定を先にまとめる。
	let mut extra = Vec::new();
	let mut libraries = Vec::new();

	// 外部ライブラリは、書いた Windows のアプリだけで取得する。
	if cfg!(windows) {
		let list = Config::load(&code.root)?.dependencies.windows;
		let found = dependencies::windows(&code.root, &list, std::env::consts::ARCH)?;

		for include in found.includes {
			extra.push(std::ffi::OsString::from("/I"));
			extra.push(include.into_os_string());
		}

		libraries = found.libraries;
	}

	// 前処理の結果には、include した全てのヘッダーの中身が入る。場所を問わず変更を検出できる。
	let mut key = reuse::Key::new()?;
	let mut preprocess = compiler(&headers)?;

	preprocess
		.args(&extra)
		.args(if cfg!(windows) {
			&["/EP"][..]
		} else {
			&["-E", "-P"][..]
		})
		.args(&files)
		.current_dir(work.path());
	key.feed(format!("{preprocess:?}").replace(&format!("{:?}", work.path()), ""));
	key.output(&mut preprocess, HELP)?;
	key.feed(compiler_version(&headers)?);
	key.feed([u8::from(strip)]);

	for path in &libraries {
		key.file(path)?;
	}

	let directory = library
		.parent()
		.context("There is no place to put the library")?;

	reuse::reuse("cpp", key, directory, |stage| {
		let mut command = compiler(&headers)?;

		command.args(&extra);
		link(&mut command, Path::new(output), strip);

		// `__FILE__` と `assert` に、ビルドした人のフォルダー名を残さない。
		if strip && cfg!(not(windows)) {
			command.arg(format!("-ffile-prefix-map={}=app", code.root.display()));
		}

		command.args(&libraries);
		compile(command.args(&files).current_dir(work.path()), HELP)?;
		fs::copy(work.path().join(output), stage.join(output))
			.with_context(|| format!("Cannot create {}", library.display()))?;
		Ok(())
	})
}

/// コンパイラの版。cl.exe は引数なしで実行すると、標準エラーに版を出す。
fn compiler_version(headers: &Path) -> Result<Vec<u8>> {
	let mut command = compiler(headers)?;
	let mut version = if cfg!(windows) {
		let mut plain = Command::new(command.get_program());

		plain.envs(
			command
				.get_envs()
				.filter_map(|(name, value)| Some((name, value?))),
		);
		plain
	} else {
		command = Command::new(command.get_program());
		command.arg("--version");
		command
	};
	let result = version
		.output()
		.with_context(|| format!("Cannot check the compiler version. {HELP}"))?;

	Ok([result.stdout, result.stderr].concat())
}

/// コンパイラがないときの案内。
const HELP: &str = if cfg!(windows) {
	"Install \"Desktop development with C++\" from Visual Studio Build Tools"
} else {
	"Install g++ or clang++ (on Ubuntu: sudo apt install g++)"
};

/// Rust のリンクにも使う Visual Studio の cl.exe。PATH の設定は要らない。
///
/// 実行時ライブラリは dll に含め、利用者の PC に追加のインストールを求めない。
#[cfg(windows)]
fn compiler(headers: &Path) -> Result<Command> {
	let mut command = find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe")
		.with_context(|| format!("cl.exe not found. {HELP}"))?
		.to_command();
	let mut include = std::ffi::OsString::from("/I");

	include.push(headers);
	command
		.args([
			"/nologo",
			"/utf-8",
			"/std:c++17",
			"/EHsc",
			"/O2",
			"/MP",
			"/MT",
			"/LD",
			"/DNOMINMAX",
			"/DUNICODE",
			"/D_UNICODE",
		])
		.arg(include);
	Ok(command)
}

/// 出力先の指定。cl.exe は頼まない限り記号を dll に入れないので、取り除く指定は要らない。
#[cfg(windows)]
fn link(command: &mut Command, output: &Path, _strip: bool) {
	let mut result = std::ffi::OsString::from("/Fe:");

	result.push(output);
	command.arg(result);
}

/// PATH にある標準の C++ コンパイラ。
#[cfg(not(windows))]
fn compiler(headers: &Path) -> Result<Command> {
	let mut command = Command::new("c++");

	command
		.args([
			"-std=c++17",
			"-O2",
			"-shared",
			"-fPIC",
			"-fvisibility=hidden",
			"-pthread",
			"-I",
		])
		.arg(headers);
	Ok(command)
}

/// 出力先の指定。`strip` なら、公開しない関数の名前などの記号を配布物に入れない。
#[cfg(not(windows))]
fn link(command: &mut Command, output: &Path, strip: bool) {
	command.arg("-o").arg(output);

	if strip {
		command.arg("-s");
	}
}
