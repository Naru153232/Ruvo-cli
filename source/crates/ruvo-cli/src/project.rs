//! プロジェクトの雛形生成と、実行前の型・構文検査を担当する。

use crate::i18n;
use crate::language::{self, Language};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use ruvo_compiler::Compiler;

mod components;

/// 雛形の画面。文は英語で、表示言語に訳して置く。
const APP: &str = include_str!("../template/App.tsx");
/// 作成したアプリで AI と人が読む書き方の早見表。
const GUIDE: &str = include_str!("../../../docs/ai-guide.md");
/// 雛形の画面のスタイル。コメントは表示言語に訳して置く。
const CSS: &str = include_str!("../template/App.module.css");
/// 対象ごとのアプリ ID、配布用の署名、公開設定の例。
const SETTINGS: &str = include_str!("../template/ruvo.config.ts");
/// 最初に実行するファイル。`render` で画面を表示する。
const INDEX: &str = include_str!("../template/index.ts");
/// 雛形の画面に表示するロゴ。
const LOGO: &str = include_str!("../template/assets/logo.svg");
/// 雛形の画面に表示するマスコットのきつね。
const MASCOT: &str = include_str!("../template/assets/mascot.svg");
const CONFIG: &str = include_str!("../../../examples/counter/tsconfig.json");
/// アプリ内で SDK を置く場所。
/// 以前の版が型を置いていた場所。
const LEGACY_DIR: &str = "types/ruvo";

/// 作成するアプリの設定。ID と名前はフォルダ名から決める。
fn app_config(name: &str) -> String {
	// ID に使えるのは英字で始まる英数字だけ。
	let mut id: String = name
		.chars()
		.filter(char::is_ascii_alphanumeric)
		.collect::<String>()
		.to_ascii_lowercase();

	if !id.starts_with(|c: char| c.is_ascii_alphabetic()) {
		id.insert_str(0, "app");
	}

	// 表示名は 60 文字まで。name_of を通った名前は ASCII だけになる。
	let title = &name[..name.len().min(60)];

	// フォルダ名は翻訳せず、名前に使えない記号を含む目印にだけ値を入れる。
	localized(language::current(), SETTINGS)
		.replace("$title", title)
		.replace("$id", &id)
}

/// パスの末尾だけをアプリ名とし、Windows でも利用できる名前に限定する。
fn name_of(root: &Path) -> Result<&str> {
	let name = root.file_name().and_then(|v| v.to_str()).unwrap_or("");
	let valid = name
		.as_bytes()
		.first()
		.is_some_and(u8::is_ascii_alphanumeric)
		&& name.len() <= 100
		&& name
			.bytes()
			.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
	let upper = name.to_ascii_uppercase();
	let reserved = matches!(upper.as_str(), "CON" | "AUX" | "PRN" | "NUL")
		|| ["LPT", "COM"].iter().any(|prefix| {
			upper
				.strip_prefix(prefix)
				.is_some_and(|s| matches!(s.as_bytes(), [b'1'..=b'9']))
		});

	ensure!(
		valid && !reserved,
		"Project names use letters, digits, - and _ starting with a letter or digit (up to 100), and must not be reserved"
	);
	Ok(name)
}

/// 既存のディレクトリやリンクは上書きしない。部品と型は、最後にインストールする node_modules/ruvo を参照する。
pub fn create(root: &Path, source: &Path) -> Result<()> {
	let name = name_of(root)?;

	fs::create_dir(root).with_context(|| {
		format!(
			"Cannot create {}. Avoid existing files and check the parent directory",
			root.display()
		)
	})?;
	populate(root, name, source)
}

/// 既存フォルダでは衝突をすべて確認してから生成し、既存の .gitignore、AGENTS.md、設定には触れない。
pub fn init(root: &Path, source: &Path) -> Result<()> {
	let root = root
		.canonicalize()
		.context("Specify an existing directory")?;

	ensure!(root.is_dir(), "Specify a directory");

	for name in ["src", "tsconfig.json", "package.json"] {
		match root.join(name).symlink_metadata() {
			Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
			Ok(_) => bail!("{name} already exists. Existing files are not overwritten"),
			Err(err) => return Err(err.into()),
		}
	}

	let name = name_of(&root).unwrap_or("ruvo-app");

	populate(&root, name, source)
}

/// 雛形の英語の文を、指定した言語の訳に置き換える。訳がなければ原文のまま。
fn localized(language: &Language, text: &str) -> String {
	language
		.template
		.lines()
		.filter(|line| !line.starts_with('#'))
		.filter_map(|line| line.split_once('\t'))
		.fold(text.to_owned(), |text, (english, translation)| {
			text.replace(english, translation)
		})
}

/// 新しいプロジェクトのアプリと、この CLI と同じ版の npm パッケージ `ruvo` の依存を生成する。
fn populate(root: &Path, name: &str, source: &Path) -> Result<()> {
	fs::create_dir_all(root.join("src/assets"))?;
	let config = CONFIG.replace("../../packages/ruvo/src/", "./node_modules/ruvo/src/");
	let package = format!(
		"{{\n\t\"name\": \"{}\",\n\t\"private\": true,\n\t\"{}\": \"cli\",\n\t\"dependencies\": {{\n\t\t\"ruvo\": \"{}\"\n\t}},\n\t\"devDependencies\": {{\n\t\t\"typescript\": \"5.9.3\"\n\t}}\n}}\n",
		name.to_ascii_lowercase(),
		crate::deps::MARKER,
		crate::deps::sdk_spec()
	);

	// 画面の文言とコメントは、CLI の表示言語に合わせる。
	let language = language::current();
	let (app, css) = (localized(language, APP), localized(language, CSS));
	let index = localized(language, INDEX);

	// リポジトリ内の文書への相対リンクは、作成先では辿れないため文字だけにする。
	let guide = GUIDE.replace("[CSS 対応表](css-compatibility.md)", "Ruvo の CSS 対応表");

	let settings = app_config(name);

	for (file, text) in [
		("ruvo.config.ts", settings.as_str()),
		("src/index.ts", index.as_str()),
		("src/App.tsx", app.as_str()),
		("src/App.module.css", css.as_str()),
		("src/assets/logo.svg", LOGO),
		("src/assets/mascot.svg", MASCOT),
		("AGENTS.md", guide.as_str()),
		("tsconfig.json", config.as_str()),
		("package.json", package.as_str()),
		(
			".gitignore",
			".ruvo/\n*.ruvo-lock\nnode_modules/\n.yarn/\n.pnp.*\ndist/\n.DS_Store\n.env\n.env.*\n!.env.example\n",
		),
	] {
		if matches!(file, ".gitignore" | "AGENTS.md" | "ruvo.config.ts")
			&& root.join(file).symlink_metadata().is_ok()
		{
			continue;
		}

		File::create_new(root.join(file))?.write_all(text.as_bytes())?;
	}

	println!("Created {}.", root.display());

	// 雛形は作成できているので、インストールの失敗では止めない。次の dev や check でもう一度試す。
	if let Err(error) = crate::deps::ensure_installed(root, source) {
		eprintln!("Could not install the dependencies: {error:#}");
	}

	crate::deps::fetch_crates(source);

	crate::doctor::report_missing(root, source);

	print_next_steps(root);
	Ok(())
}

/// この OS で使える起動の仕方と、ドキュメントの場所を表示する。
fn print_next_steps(root: &Path) {
	let here = std::env::current_dir().and_then(|folder| folder.canonicalize());
	let same = here.ok() == root.canonicalize().ok();
	let targets: &[&str] = if cfg!(target_os = "macos") {
		&["ios", "android", "web", "macos"]
	} else if cfg!(windows) {
		&["android", "web", "windows"]
	} else {
		&["android", "web", "linux"]
	};

	println!();
	println!("Next steps:");

	if !same {
		let folder = root.display().to_string();

		if folder.contains(' ') {
			println!("  cd \"{folder}\"");
		} else {
			println!("  cd {folder}");
		}
	}

	for target in targets {
		println!("  ruvo dev {target}");
	}

	println!("Documentation: https://ruvodev.com");
}

/// 検査用の公式 TypeScript をアプリ側、Ruvo の開発環境の順に探す。
pub fn typescript_module(root: &Path, source: &Path) -> Option<std::path::PathBuf> {
	[root.to_path_buf(), source.join("packages/ruvo")]
		.into_iter()
		.map(|base| base.join("node_modules/typescript"))
		.find(|module| module.join("bin/tsc").is_file())
		.and_then(|module| module.canonicalize().ok())
}

/// ローカルに TypeScript がなければ PATH の tsc を使う。自動ダウンロードは行わない。
pub fn typescript(root: &Path, source: &Path) -> Command {
	if let Some(module) = typescript_module(root, source) {
		let mut node = Command::new("node");

		node.arg(module.join("bin/tsc"));
		return node;
	}

	Command::new(if cfg!(windows) { "tsc.cmd" } else { "tsc" })
}

/// 型検査に必要な実行環境がそろっているか確認する。
pub fn has_typescript(root: &Path, source: &Path) -> bool {
	typescript(root, source)
		.arg("--version")
		.output()
		.is_ok_and(|out| out.status.success())
}

/// 依存解決と CSS を Rust で検査し、型検査ではユーザーのビルド成果物を生成しない。
pub fn check(root: &Path, source: &Path, entry: &str) -> Result<()> {
	validate(root, source, entry, Check::Project).map(drop)
}

/// 配布処理でも、型検査した直後の変換結果をそのまま使う。
pub fn checked(root: &Path, source: &Path, entry: &str) -> Result<ruvo_compiler::UpdateSet> {
	Ok(validate(root, source, entry, Check::Build)?.0)
}

/// inspect はビルドと同じ変換から得た UI の集計を使う。
pub fn inspected(
	root: &Path,
	source: &Path,
	entry: &str,
) -> Result<(ruvo_compiler::UpdateSet, ruvo_compiler::UiReport)> {
	let (files, compiler) = validate(root, source, entry, Check::Build)?;

	Ok((files, compiler.ui_summary().cloned().unwrap_or_default()))
}

/// 測定中も型検査と同じ公開設定を使う。測定対象にディスクキャッシュの読み書きを含めない。
pub fn benchmark_compiler(root: &Path, source: &Path, entry: &str) -> Result<Compiler> {
	Ok(validate(root, source, entry, Check::Benchmark)?.1)
}

/// 通常の型検査に、保守性のための追加の診断を有効にする。
pub fn lint(root: &Path, source: &Path, entry: &str) -> Result<()> {
	crate::config::Config::load(root)?;
	validate(root, source, entry, Check::Lint).map(drop)
}

/// 変換結果の保存先。消しても次の変換で作り直す。
pub fn compiler_cache(root: &Path) -> PathBuf {
	root.join(".ruvo/cache/compiler")
}

/// アプリに入る npm パッケージの、確認した方がよい処理を知らせる。ビルドは止めない。
fn report_packages(compiler: &Compiler) {
	for package in compiler.package_report() {
		eprintln!("Check this package: {} {}", package.name, package.version);

		for (finding, file) in package.findings {
			eprintln!("  - {finding} [{file}]");
		}
	}
}

/// 設定ファイルの構文が壊れていると、後に並ぶ型エラーは原因ではないので、設定の行だけを返す。
fn type_errors(output: &str) -> String {
	let config: Vec<&str> = output
		.lines()
		.filter(|line| line.contains("tsconfig.json(") && line.contains(": error TS1"))
		.collect();

	if config.is_empty() {
		return output.to_string();
	}

	config.join("\n") + "\n"
}

/// 型検査に加える診断と、変換結果をディスクに保存するかを決める。
enum Check {
	Build,
	Project,
	Lint,
	Benchmark,
}

/// CLI ごとの診断と記録先を選び、変換と並行して TypeScript の検査を始める。
fn start_typecheck(
	root: &Path,
	source: &Path,
	config: &Path,
	check: &Check,
) -> std::io::Result<Child> {
	// 前回の型検査の記録を使い、変わったファイルとその影響先だけを調べ直す。
	// 記録の照合は TypeScript が行う。指定の違う lint とは別のファイルにする。
	let (record, flags): (&str, &[&str]) = match check {
		Check::Build | Check::Project | Check::Benchmark => ("typecheck.tsbuildinfo", &[]),
		Check::Lint => (
			"lint.tsbuildinfo",
			&[
				"--noUnusedLocals",
				"--noUnusedParameters",
				"--noImplicitReturns",
				"--noFallthroughCasesInSwitch",
			],
		),
	};
	let record = root.join(".ruvo/cache").join(record);

	typescript(root, source)
		.args(flags)
		.args(["--noEmit", "--incremental", "--tsBuildInfoFile"])
		.arg(record)
		.args(["--pretty", "false", "-p"])
		.arg(config)
		.stdout(Stdio::piped())
		.spawn()
}

/// CSS、依存グラフと TypeScript を検査し、変換結果と検査したコンパイラを返す。
fn validate(
	root: &Path,
	source: &Path,
	entry: &str,
	check: Check,
) -> Result<(ruvo_compiler::UpdateSet, Compiler)> {
	let root = root.canonicalize().context("Specify the app directory")?;
	let config = root.join("tsconfig.json");

	ensure!(
		config.is_file(),
		"{} does not exist. Point --root to the app",
		config.display()
	);
	// 開発以外は、配布と同じ入力の公開設定を使う。
	let settings = crate::config::Config::load(&root)?;
	let mode = crate::env_file::Mode::Build;
	let public_env = crate::env_file::load(&root, &settings, mode)?;

	// 型検査が読むので、ネイティブコードの宣言を先に用意する。
	ruvo_compiler::write_native_types(&root)?;

	let checker = start_typecheck(&root, source, &config, &check);
	let mut compiler = Compiler::new(&root, entry)
		.with_public_env(public_env)
		.with_allow_http(settings.allow_http);

	if !matches!(check, Check::Benchmark) {
		compiler = compiler.with_cache(compiler_cache(&root));
	}

	let update = match compiler.build_all() {
		Ok(update) => update,
		Err(error) => {
			// 変換の失敗を先に知らせるため、型検査は待たずに終了させる。
			if let Ok(mut checker) = checker {
				let _ = checker.kill();
				let _ = checker.wait();
			}

			return Err(error.into());
		}
	};

	// 変換できても、入口が画面を返さなければ空の画面になるため、ここで止める。
	if let Some(problem) = compiler.entry_problem() {
		if let Ok(mut checker) = checker {
			let _ = checker.kill();
			let _ = checker.wait();
		}

		return Err(ruvo_compiler::Diagnostics(vec![problem]).into());
	}

	let checked = checker
		.and_then(Child::wait_with_output)
		.context("Cannot start TypeScript. Check Node.js and npm install")?;

	let output = type_errors(&String::from_utf8_lossy(&checked.stdout));

	let errors = if checked.status.success() {
		eprint!("{output}");
		None
	} else {
		Some(crate::report::TypeErrors::parse(&root, output))
	};

	if matches!(check, Check::Project | Check::Lint) {
		components::report(
			&compiler,
			settings.platforms.as_deref(),
			errors
				.as_ref()
				.map_or(&[], |errors| errors.diagnostics.as_slice()),
		);
	}

	if let Some(errors) = errors {
		// 表示は呼び出し元で行う。`--json` では位置を分けて返す。
		return Err(errors.into());
	}

	crate::styles::report(&root, &update.styles);
	report_packages(&compiler);
	eprintln!(
		"Check passed • {} modules, {} CSS files",
		update.modules.len(),
		update.styles.len()
	);
	Ok((update, compiler))
}

/// 配布物と同じ一括置換を使い、型の一部だけが新しくなる状態を避ける。
///
/// types/ruvo を持つ以前のプロジェクトは、CLI に埋め込んだ SDK で更新する。
fn write_sdk(root: &Path, relative: &str) -> Result<()> {
	let output = crate::output::Output::new(root, Path::new(relative))?;
	let stage = output.staging();

	fs::create_dir(&stage)?;
	fs::write(
		stage.join("config.ts"),
		include_str!("../../../packages/ruvo/src/config.ts"),
	)?;

	// 型だけのファイルは変換の対象ではないので、SDK_SOURCES に含まれない。
	fs::write(
		stage.join("env.d.ts"),
		include_str!("../../../packages/ruvo/src/env.d.ts"),
	)?;
	fs::write(
		stage.join("web.d.ts"),
		include_str!("../../../packages/ruvo/src/web.d.ts"),
	)?;

	// `ruvo/clock` は exports で選ぶので、paths で読む以前の構成には同じ名前で置く。
	fs::write(
		stage.join("clock.ts"),
		include_str!("../../../packages/ruvo/src/clock-app.d.ts"),
	)?;

	for (_, file, text) in ruvo_compiler::SDK_SOURCES {
		File::create_new(stage.join(file))?.write_all(text.as_bytes())?;
	}

	output.publish()?;
	Ok(())
}

/// アプリの依存と SDK を新しくし、変わったものだけを表示する。アプリの実装には触れない。
pub fn update(root: &Path, source: &Path) -> Result<()> {
	let root = root.canonicalize()?;

	ensure!(
		root.join("tsconfig.json").is_file(),
		"tsconfig.json is missing. Point to a project created with ruvo init. To update the CLI itself, run ruvo upgrade"
	);

	// types/ruvo を持つ以前のプロジェクトは、同じ場所を更新する。
	let marker = root.join("types/.ruvo.ruvo-sha256");
	let legacy = marker.is_file();

	ensure!(
		legacy || crate::deps::depends_on_package(&root),
		"package.json does not depend on ruvo. Point to a project created with ruvo init"
	);

	// パッケージ管理の道具の表示は、失敗したときだけ出す。
	crate::package_manager::silence();

	let _ = crate::pnp::link(&root);
	let before = crate::updates::installed(&root);
	let types_before = fs::read(&marker).ok();

	if legacy {
		crate::updates::update_all(&root, false)?;
		write_sdk(&root, LEGACY_DIR)?;
		crate::pnp::link(&root)?;
	} else {
		crate::deps::update_packages(&root, source)?;
	}

	crate::config::migrate(&root, true, false)?;
	let changed = crate::updates::changes(&before, &crate::updates::installed(&root));
	let types_changed = legacy && fs::read(&marker).ok() != types_before;

	// 手元の SDK を置いたときは、`ruvo` の行に開発版の番号を付ける。
	let development = if crate::deps::is_clone(source) {
		env!("RUVO_VERSION_TEXT")
			.strip_prefix(env!("CARGO_PKG_VERSION"))
			.unwrap_or_default()
	} else {
		""
	};

	for line in &changed {
		if (line.starts_with("ruvo ") || line.starts_with("@ruvodev/core "))
			&& line.ends_with(env!("CARGO_PKG_VERSION"))
		{
			println!("{line}{development}");
		} else {
			println!("{line}");
		}
	}

	if types_changed {
		println!("Updated types/ruvo to SDK {}", env!("CARGO_PKG_VERSION"));
	}

	if changed.is_empty() && !types_changed {
		println!("No packages were updated");
	}

	Ok(())
}

/// 整形のスクリプトが出す文を、表示言語にする。`{}` はスクリプトが値を入れる場所。
fn format_messages() -> [String; 5] {
	[
		"{} is not UTF-8",
		"The file changed while formatting {}",
		"A src directory is required",
		"Checked {} files, {} differ",
		"Checked {} files, {} formatted",
	]
	.map(i18n::tr)
}

/// TypeScript の言語サービスをローカルで起動する。
pub fn format(root: &Path, source: &Path, check: bool) -> Result<()> {
	let module = typescript_module(root, source).context("Install TypeScript with npm install")?;
	let status = Command::new("node")
		.args(["-e", include_str!("format.cjs")])
		.arg(module)
		.arg(if check { "check" } else { "write" })
		.arg(serde_json::to_string(&format_messages())?)
		.current_dir(root)
		.status()
		.context("Cannot start Node.js")?;

	ensure!(status.success(), "Check the formatting result");
	Ok(())
}
