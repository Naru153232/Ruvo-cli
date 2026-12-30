//! アプリのソースに置かれた Swift、Kotlin、Java、C++ を、TS から import できるようにする。
//!
//! 主な機能
//! - 拡張子のない `import { hello } from "./native/Greeter"` から、`Greeter.swift` などを見つける
//! - 公開された関数の名前と型を読み、呼び出し用のモジュールと `Greeter.d.ts` を作る
//! - CLI が各 OS のビルドに渡すファイルを集める
//!
//! ネイティブコードの変換はそれぞれのコンパイラに任せ、ここでは関数の宣言だけを読む。

mod clean;
mod decl;
mod parse;
mod types;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::script::{self, Script};
use crate::{Diagnostic, Diagnostics, diagnostics, resolve};

pub use decl::{NativeField, NativeShape, NativeType};

/// ホストの機能名の前置き。SDK の機能と重ならないようにする。
const PREFIX: &str = "app_";
/// 自動で作る型の先頭の行。利用者が書いた同じ名前のファイルは上書きしない。
const MARKER: &str = "// ruvo が自動で作る型です。編集しても元に戻ります。\n";
/// アプリのソースのフォルダー。補助のファイルもここから集める。
const FOLDER: &str = "src";
/// 名前の長さの上限。Engine の NATIVE_NAME_BYTES から前置きを除いたもの。
const MAX_NAME: usize = 60;

/// ネイティブコードの言語。型は、この順で最初に見つかったものを使う。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeLanguage {
	/// iOS と macOS。
	Swift,
	/// Android。
	Kotlin,
	/// Android。
	Java,
	/// Windows と Linux。
	Cpp,
}

impl NativeLanguage {
	const ALL: [Self; 4] = [Self::Swift, Self::Kotlin, Self::Java, Self::Cpp];

	/// ソースとして扱う拡張子。
	fn extensions(self) -> &'static [&'static str] {
		match self {
			Self::Swift => &["swift"],
			Self::Kotlin => &["kt"],
			Self::Java => &["java"],
			Self::Cpp => &["cpp", "cc", "cxx"],
		}
	}

	/// パスの拡張子から言語を調べる。
	pub fn of(path: &Path) -> Option<Self> {
		let extension = path.extension()?.to_str()?;

		Self::ALL
			.into_iter()
			.find(|language| language.extensions().contains(&extension))
	}
}

/// 関数の引数一つ。
#[derive(Clone, Debug)]
pub struct NativeParameter {
	pub name: String,
	/// Swift の呼び出しで付ける名前。付けないなら None。
	pub label: Option<String>,
	/// ソースに書かれた型。
	pub source_type: String,
	/// TS の型。
	pub ts: String,
}

/// TS から呼べる関数一つ。
#[derive(Clone, Debug)]
pub struct NativeFunction {
	pub name: String,
	pub parameters: Vec<NativeParameter>,
	/// ソースに書かれた戻り値の型。値を返さなければ None。
	pub result: Option<String>,
	/// TS の戻り値の型。
	pub result_ts: String,
	/// インスタンスを作らずに呼べるか。
	pub is_static: bool,
	/// クラスの外に書かれているか。
	pub top_level: bool,
	/// `#if` の枝の中にあるとき、その枝が選ばれる条件。
	pub condition: Option<String>,
	/// 囲む `#if` の番号と、枝の番号を、外側から並べたもの。
	branches: Vec<(usize, usize)>,
	/// 診断に使う、ソースの中の位置。
	offset: usize,
}

impl NativeFunction {
	/// 両方が同時にコンパイルされる書き方か。
	///
	/// 別の `#if` に分かれたものが同時に選ばれたときは、その言語のコンパイラが知らせる。
	fn coexists(&self, other: &Self) -> bool {
		self.branches.starts_with(&other.branches) || other.branches.starts_with(&self.branches)
	}
}

/// 一つの言語で書かれた実装。
#[derive(Clone, Debug)]
pub struct NativeSource {
	pub language: NativeLanguage,
	/// プロジェクトからの相対パス。
	pub id: String,
	/// 実際の場所。
	pub path: PathBuf,
	/// Java と Kotlin のパッケージ。
	pub package: Option<String>,
	/// `@file:JvmName` で決めた、クラスの外の関数が入るクラスの名前。
	pub file_class: Option<String>,
	pub functions: Vec<NativeFunction>,
	/// 同じファイルの構造体と列挙型。
	pub types: Vec<NativeType>,
	/// ネイティブの UI 部品か。
	pub view: bool,
	/// 診断の行と列を求めるためのソース。
	text: String,
}

/// 同じ名前の実装をまとめたもの。TS からは一つのモジュールに見える。
#[derive(Clone, Debug)]
pub struct NativeUnit {
	/// ファイル名から拡張子を除いたもの。クラスの名前にもなる。
	pub name: String,
	pub sources: Vec<NativeSource>,
}

impl NativeUnit {
	/// `id` と同じ名前の実装をすべて読み、関数の宣言を調べる。
	pub fn load(root: &Path, id: &str) -> Result<Self, Diagnostics> {
		let base = id.rsplit_once('.').map_or(id, |(base, _)| base);
		let name = base.rsplit('/').next().unwrap_or(base).to_owned();
		let fail =
			|file: &str, message: String| Diagnostics(vec![diagnostics::whole_file(file, message)]);

		if !parse::is_identifier(&name) || name.len() > MAX_NAME {
			return Err(fail(
				id,
				format!(
					"Native code file names must be alphanumerics usable as a class name, up to {MAX_NAME} characters"
				),
			));
		}

		let mut unit = Self {
			name,
			sources: Vec::new(),
		};

		for (language, id) in files_of(root, base) {
			let path = resolve::local_file(root, &id).map_err(|reason| fail(&id, reason))?;
			let text = fs::read_to_string(&path)
				.map_err(|error| fail(&id, format!("cannot read: {error}")))?;
			let parsed =
				parse::read(language, &unit.name, &text).map_err(|(offset, message)| {
					Diagnostics(vec![diagnostics::at(&id, &text, offset, message)])
				})?;

			if parsed.functions.is_empty() && !parsed.view {
				return Err(fail(&id, parse::missing(language, &unit.name)));
			}

			unit.sources.push(NativeSource {
				language,
				id,
				path,
				package: parsed.package,
				file_class: parsed.file_class,
				functions: parsed.functions,
				types: parsed.types,
				view: parsed.view,
				text,
			});
		}

		unit.check()?;
		Ok(unit)
	}

	/// ネイティブの UI 部品か。
	pub fn is_view(&self) -> bool {
		self.sources.iter().any(|source| source.view)
	}

	/// 部品が送るイベントの名前と、値の TS の型。`Events` という型の項目で宣言する。
	fn events(&self) -> Vec<&NativeField> {
		self.sources
			.iter()
			.flat_map(|source| &source.types)
			.find(|item| item.name == "Events")
			.and_then(|item| match &item.shape {
				NativeShape::Record(fields) => Some(fields.iter().collect()),
				NativeShape::Choice(_) => None,
			})
			.unwrap_or_default()
	}

	/// 言語ごとに引数の数が違うと、TS から同じように呼べない。
	fn check(&self) -> Result<(), Diagnostics> {
		if self.is_view() && self.sources.iter().any(|source| !source.view) {
			return Err(Diagnostics(vec![diagnostics::whole_file(
				&self.sources[0].id,
				format!(
					"{} must be a UI component in every language, or functions in every language",
					self.name
				),
			)]));
		}

		let known = self.functions();

		// 関数はファイル名のオブジェクトにもまとめて公開するので、その名前が使える必要がある。
		if !self.is_view() && (parse::is_reserved(&self.name) || self.name == "onEvent") {
			return Err(Diagnostics(vec![diagnostics::whole_file(
				&self.sources[0].id,
				format!(
					"{} collides with a name used in TS. Use a different file name",
					self.name
				),
			)]));
		}

		for source in &self.sources {
			for (index, function) in source.functions.iter().enumerate() {
				let fail = |message: String| {
					Diagnostics(vec![diagnostics::at(
						&source.id,
						&source.text,
						function.offset,
						message,
					)])
				};
				let repeated = source.functions[..index]
					.iter()
					.any(|other| other.name == function.name && other.coexists(function));

				if function.name == self.name {
					return Err(fail(format!(
						"{} has the same name as the file. Give the function a different name",
						function.name
					)));
				}

				if repeated {
					return Err(fail(format!(
						"There are two {}. Give functions called from TS different names",
						function.name
					)));
				}

				let same = known
					.iter()
					.find(|other| other.name == function.name)
					.is_none_or(|other| other.parameters.len() == function.parameters.len());

				if !same {
					return Err(fail(format!(
						"Make the number of arguments of {} match the implementations in other languages",
						function.name
					)));
				}
			}
		}

		Ok(())
	}

	/// Engine とホストに渡す機能の名前。
	pub fn module(&self) -> String {
		format!("{PREFIX}{}", self.name)
	}

	/// 指定した言語の実装。
	pub fn source(&self, language: NativeLanguage) -> Option<&NativeSource> {
		self.sources
			.iter()
			.find(|source| source.language == language)
	}

	/// 全言語の関数を、名前が重ならないように並べる。
	fn functions(&self) -> Vec<&NativeFunction> {
		let mut found: Vec<&NativeFunction> = Vec::new();

		for function in self.sources.iter().flat_map(|source| &source.functions) {
			if !found.iter().any(|other| other.name == function.name) {
				found.push(function);
			}
		}

		found
	}

	/// 呼び出しを SDK に渡すモジュール。
	fn script(&self) -> String {
		let module = self.module();

		if self.is_view() {
			let events: Vec<String> = self
				.events()
				.iter()
				.map(|event| format!("\"{}\"", event.name))
				.collect();

			return format!(
				"import {{ nativeView }} from \"ruvo/native\";\n\
				 export const {} = nativeView(\"{module}\", [{}]);\n",
				self.name,
				events.join(", ")
			);
		}

		// 読み込む名前は `_` で始め、アプリの関数名と重ならないようにする。
		let mut text = String::from(
			"import { nativeEvents as _events, nativeFunction as _function } from \"ruvo/native\";\n",
		);

		for function in self.functions() {
			let name = &function.name;

			text.push_str(&format!(
				"export const {name} = _function(\"{module}\", \"{name}\");\n"
			));
		}

		text.push_str(&format!("export const onEvent = _events(\"{module}\");\n"));
		// `クラス名.関数名()` で呼べるようにする。
		text.push_str(&format!(
			"export const {} = {{ {} }};\n",
			self.name,
			self.members().join(", ")
		));
		text
	}

	/// ファイル名のオブジェクトに入れる名前。
	fn members(&self) -> Vec<&str> {
		self.functions()
			.into_iter()
			.map(|function| function.name.as_str())
			.chain(["onEvent"])
			.collect()
	}

	/// エディターと型検査が読む宣言。
	fn declarations(&self) -> String {
		let mut text = String::from(MARKER);
		let mut named: Vec<&str> = Vec::new();

		// 言語ごとに同じ名前の型があれば、先の実装のものを使う。
		for item in self.sources.iter().flat_map(|source| &source.types) {
			if !named.contains(&item.name.as_str()) {
				named.push(&item.name);
				text.push_str(&item.declaration());
			}
		}

		if self.is_view() {
			let handlers: String = self
				.events()
				.iter()
				.map(|event| {
					let mut name = event.name.clone();

					name[..1].make_ascii_uppercase();
					format!("\ton{name}?: (data: {}) => void;\n", event.ts)
				})
				.collect();
			let props = if named.contains(&"Props") {
				"Props"
			} else {
				"{}"
			};

			text.push_str(&format!(
				"export declare const {}: import(\"ruvo/jsx-runtime\").Component<{props} & {{\n\
				 \tstyle?: string | Record<string, string | number>;\n{handlers}}}>;\n",
				self.name
			));
			return text;
		}

		for function in self.functions() {
			let parameters: Vec<String> = function
				.parameters
				.iter()
				.map(|item| {
					let mark = if parse::is_reserved(&item.name) {
						"_"
					} else {
						""
					};

					format!("{}{mark}: {}", item.name, item.ts)
				})
				.collect();

			text.push_str(&format!(
				"export declare function {}({}): Promise<{}>;\n",
				function.name,
				parameters.join(", "),
				function.result_ts
			));
		}

		text.push_str(
			"/** ネイティブコードが送る値を受け取る。戻り値を呼ぶと受け取りをやめる。 */\n\
			 export declare function onEvent<T = any>(name: string, listener: (data: T) => void): () => void;\n",
		);

		let members: String = self
			.members()
			.iter()
			.map(|name| format!("\t{name}: typeof {name};\n"))
			.collect();

		text.push_str(&format!(
			"/** `{name}.関数名()` の形で呼ぶ。 */\nexport declare const {name}: {{\n{members}}};\n",
			name = self.name
		));
		text
	}
}

/// 拡張子のない `base` に対応する、言語ごとのファイル。
fn files_of(root: &Path, base: &str) -> Vec<(NativeLanguage, String)> {
	NativeLanguage::ALL
		.into_iter()
		.filter_map(|language| {
			let id = language
				.extensions()
				.iter()
				.map(|extension| format!("{base}.{extension}"))
				.find(|id| root.join(id).is_file())?;

			Some((language, id))
		})
		.collect()
}

/// ネイティブコードのモジュールの id か。
pub(crate) fn is_native(id: &str) -> bool {
	NativeLanguage::of(Path::new(id)).is_some()
}

/// TS と CSS の解決に失敗した `base` に対応する、ネイティブコードの id。
pub(crate) fn probe(root: &Path, base: &str) -> Option<String> {
	files_of(root, base).into_iter().next().map(|(_, id)| id)
}

/// 宣言を読み、Engine 用のモジュールに変換する。
pub(crate) fn compile(root: &Path, id: &str) -> Result<Script, Vec<Diagnostic>> {
	let unit = NativeUnit::load(root, id).map_err(|error| error.0)?;
	let mut script = script::compile(Path::new(""), "native-code.js", &unit.script())?;

	// 元のソースに対応する行がないので、ソースマップは付けない。
	script.map = None;
	Ok(script)
}

/// `src` の中のファイルを、名前の順に集める。隠しフォルダーと生成物は見ない。
fn walk(root: &Path) -> Vec<PathBuf> {
	let mut found = Vec::new();
	let mut pending = vec![root.join(FOLDER)];

	while let Some(folder) = pending.pop() {
		let Ok(entries) = fs::read_dir(&folder) else {
			continue;
		};

		for entry in entries.flatten() {
			let name = entry.file_name();
			let name = name.to_string_lossy();
			// シンボリックリンクは、プロジェクトの外や循環を指すことがあるのでたどらない。
			let Ok(kind) = entry.file_type() else {
				continue;
			};

			if name.starts_with('.') || matches!(name.as_ref(), "node_modules" | "target" | "dist")
			{
				continue;
			}

			if kind.is_dir() {
				pending.push(entry.path());
			} else if kind.is_file() {
				found.push(entry.path());
			}
		}
	}

	found.sort();
	found
}

/// `src` にある、指定した言語のファイル。import されていない補助のファイルも含む。
pub fn native_files(root: &Path, language: NativeLanguage) -> Vec<PathBuf> {
	walk(root)
		.into_iter()
		.filter(|path| NativeLanguage::of(path) == Some(language))
		.collect()
}

/// `src` にある C++ のヘッダー。変わったら、読み込む側を作り直す。
pub fn native_headers(root: &Path) -> Vec<PathBuf> {
	walk(root)
		.into_iter()
		.filter(|path| {
			path.extension()
				.is_some_and(|extension| extension == "h" || extension == "hpp")
		})
		.collect()
}

/// `src` にある jar。Java と Kotlin のライブラリとして一緒に組み込む。
pub fn native_jars(root: &Path) -> Vec<PathBuf> {
	walk(root)
		.into_iter()
		.filter(|path| path.extension().is_some_and(|extension| extension == "jar"))
		.collect()
}

/// TS から import されているネイティブコードの隣に、型の宣言を置く。型検査の前に呼ぶ。
pub fn write_native_types(root: &Path) -> Result<(), Diagnostics> {
	let files = walk(root);
	let natives: Vec<&PathBuf> = files
		.iter()
		.filter(|path| NativeLanguage::of(path).is_some())
		.collect();

	// 使わないアプリでは、ソースを読まずに終える。
	if natives.is_empty() {
		return Ok(());
	}

	let scripts: Vec<String> = files
		.iter()
		.filter(|path| {
			path.to_str()
				.is_some_and(|path| resolve::is_script(path) && !path.ends_with(".d.ts"))
		})
		.filter_map(|path| fs::read_to_string(path).ok())
		.collect();
	let mut done: Vec<PathBuf> = Vec::new();
	let mut errors = Vec::new();

	for path in natives {
		let base = path.with_extension("");
		let Some(stem) = base.file_name().and_then(|name| name.to_str()) else {
			continue;
		};
		let imported = scripts.iter().any(|text| {
			text.contains(&format!("/{stem}\"")) || text.contains(&format!("/{stem}'"))
		});

		if !imported || done.contains(&base) {
			continue;
		}

		done.push(base.clone());

		// 同じ名前の TS があれば、import はそちらを指す。
		if ["ts", "tsx"]
			.iter()
			.any(|extension| base.with_extension(extension).is_file())
		{
			continue;
		}

		let Ok(relative) = path.strip_prefix(root) else {
			continue;
		};
		let id = relative.to_string_lossy().replace('\\', "/");

		match NativeUnit::load(root, &id) {
			Ok(unit) => {
				if let Err(error) = save(&base.with_extension("d.ts"), &unit.declarations()) {
					errors.push(diagnostics::whole_file(
						&id,
						format!("Cannot write type declarations: {error}"),
					));
				}
			}
			Err(error) => errors.extend(error.0),
		}
	}

	if errors.is_empty() {
		Ok(())
	} else {
		Err(Diagnostics(errors))
	}
}

/// 中身が変わったときだけ書く。利用者が書いた宣言には触れない。
fn save(path: &Path, text: &str) -> std::io::Result<()> {
	match fs::read_to_string(path) {
		Ok(current) if current == text || !current.starts_with(MARKER) => return Ok(()),
		Ok(_) => {}
		Err(error) if error.kind() == ErrorKind::NotFound => {}
		Err(error) => return Err(error),
	}

	fs::write(path, text)
}
