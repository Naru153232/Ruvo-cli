//! 足りない開発ツールを、利用者の許可を得てから導入する。
//!
//! 主な機能
//! - OS と使えるパッケージ管理に合わせた導入コマンドと入手先を選ぶ
//! - `y` と答えたとき(または `--yes`)だけ実行する。既定は実行しない
//! - 導入した道具を、端末を開き直さずに使えるように PATH へ加える
//! - 次に開く端末でも使えるように、許可を得てシェルの設定や Windows の PATH に追加する

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// このプロセスが加える前の PATH。利用者の端末で使える場所の判定に使う。
static ORIGINAL_PATH: OnceLock<OsString> = OnceLock::new();

/// 利用者の端末の PATH。`refresh_path` で足した場所は含まない。
pub fn original_path() -> OsString {
	ORIGINAL_PATH
		.get()
		.cloned()
		.or_else(|| env::var_os("PATH"))
		.unwrap_or_default()
}

/// 導入の対象。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
	Rust,
	RustTarget(&'static str),
	Node,
	TypeScript,
	CCompiler,
	Msvc,
	CommandLineTools,
	Xcode,
	IosSimulator,
	Java,
	AndroidPackages,
	AndroidEmulator,
	Browser,
}

/// 実行する 1 つのコマンド。
#[derive(PartialEq, Eq)]
pub struct Step {
	program: String,
	args: Vec<String>,
	/// 実行する場所。指定がなければ今いる場所。
	folder: Option<PathBuf>,
}

impl Step {
	/// プログラムと引数からコマンドを作る。
	fn new(program: impl Into<String>, args: &[&str]) -> Self {
		Self {
			program: program.into(),
			args: args.iter().map(|arg| (*arg).to_owned()).collect(),
			folder: None,
		}
	}

	/// 利用者がそのまま端末に貼れる形にする。
	pub fn text(&self) -> String {
		let quote = |word: &String| {
			if word.contains([' ', ';', '|', '&']) {
				format!("\"{}\"", word.replace('"', "\\\""))
			} else {
				word.clone()
			}
		};
		let command = std::iter::once(&self.program)
			.chain(&self.args)
			.map(quote)
			.collect::<Vec<_>>()
			.join(" ");

		match &self.folder {
			Some(folder) => format!("cd {} && {command}", quote(&folder.display().to_string())),
			None => command,
		}
	}

	/// 入出力をそのまま利用者につないで実行する。パスワードや使用許諾の入力もできる。
	fn run(&self) -> bool {
		let mut command = Command::new(&self.program);

		command.args(&self.args);

		if let Some(folder) = &self.folder {
			command.current_dir(folder);
		}

		command.status().is_ok_and(|status| status.success())
	}
}

/// 導入の方法。`steps` が空なら、入手先から手動で導入する。
pub struct Plan {
	pub steps: Vec<Step>,
	pub url: &'static str,
}

/// コマンドが PATH にあるかを調べる。
fn exists(program: &str) -> bool {
	Command::new(program)
		.arg("--version")
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.status()
		.is_ok_and(|status| status.success())
}

/// 質問に答えられる端末かを返す。
pub fn interactive() -> bool {
	io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// macOS は Homebrew があるときだけ、そのコマンドを使う。
fn brew(args: &[&str]) -> Vec<Step> {
	if exists("brew") {
		vec![Step::new("brew", args)]
	} else {
		Vec::new()
	}
}

/// Windows は winget があるときだけ、指定の ID を導入する。
fn winget(id: &str, extra: &[&str]) -> Vec<Step> {
	if !exists("winget") {
		return Vec::new();
	}

	let mut args = vec!["install", "--id", id, "--exact"];

	args.extend_from_slice(extra);
	vec![Step::new("winget", &args)]
}

/// Linux は使えるパッケージ管理を選ぶ。名前はその順に apt、dnf、pacman、zypper 用。
fn linux_packages(names: [&[&str]; 4]) -> Vec<Step> {
	let managers: [(&str, &[&str]); 4] = [
		("apt-get", &["install", "-y"]),
		("dnf", &["install", "-y"]),
		("pacman", &["-S", "--needed", "--noconfirm"]),
		("zypper", &["--non-interactive", "install"]),
	];

	for ((manager, options), packages) in managers.into_iter().zip(names) {
		if !exists(manager) {
			continue;
		}

		let mut args: Vec<&str> = options.to_vec();

		args.extend_from_slice(packages);

		// root のコンテナには sudo がないことがあるので、あるときだけ使う。
		let step = if exists("sudo") {
			args.insert(0, manager);
			Step::new("sudo", &args)
		} else {
			Step::new(manager, &args)
		};

		return vec![step];
	}

	Vec::new()
}

/// SDK に入っている sdkmanager を探す。
fn sdkmanager() -> Option<PathBuf> {
	let name = if cfg!(windows) {
		"sdkmanager.bat"
	} else {
		"sdkmanager"
	};
	let path = crate::doctor::android_home()?
		.join("cmdline-tools/latest/bin")
		.join(name);

	path.is_file().then_some(path)
}

/// この OS での導入方法を返す。`root` はアプリ、`source` は Ruvo のソースの場所。
pub fn plan(tool: Tool, root: &Path, source: &Path) -> Plan {
	let mac = cfg!(target_os = "macos");
	let windows = cfg!(windows);
	let (steps, url) = match tool {
		Tool::Rust => {
			let steps = if windows {
				winget("Rustlang.Rustup", &[])
			} else if exists("curl") {
				let script =
					"curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y";

				vec![Step::new("sh", &["-c", script])]
			} else {
				Vec::new()
			};

			(steps, "https://rustup.rs")
		}
		Tool::RustTarget(target) => {
			// Rust を先に導入する場合に備え、rustup の有無はここでは問わない。
			let mut step = Step::new("rustup", &["target", "add", target]);

			// ソースで固定した版に追加する。
			step.folder = source.is_dir().then(|| source.to_owned());

			(vec![step], "https://rustup.rs")
		}
		Tool::Node => {
			let steps = if mac {
				brew(&["install", "node"])
			} else if windows {
				winget("OpenJS.NodeJS.LTS", &[])
			} else {
				// Linux の配布版の Node.js は古いことが多いので、公式の手順を案内する。
				Vec::new()
			};

			(steps, "https://nodejs.org/ja/download")
		}
		Tool::TypeScript => {
			let sdk = source.join("packages/ruvo");
			let folder = if root.join("package.json").is_file() {
				Some((root.to_owned(), "install"))
			} else {
				sdk.join("package.json").is_file().then_some((sdk, "ci"))
			};
			let steps = folder
				.map(|(folder, command)| {
					let name = crate::package_manager::select(&folder);
					// `ci` は npm だけにある。
					let command = if name == "npm" { command } else { "install" };
					let mut step = Step::new(crate::package_manager::program(name), &[command]);

					step.folder = Some(folder);
					vec![step]
				})
				.unwrap_or_default();

			(steps, "https://www.typescriptlang.org/download")
		}
		Tool::CCompiler => (
			linux_packages([
				&["build-essential"],
				&["gcc", "gcc-c++", "make"],
				&["base-devel"],
				&["gcc", "gcc-c++", "make"],
			]),
			"https://gcc.gnu.org/install/",
		),
		Tool::Msvc => (
			winget(
				"Microsoft.VisualStudio.2022.BuildTools",
				&[
					"--override",
					"--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended",
				],
			),
			"https://visualstudio.microsoft.com/ja/downloads/",
		),
		Tool::CommandLineTools => (
			vec![Step::new("xcode-select", &["--install"])],
			"https://developer.apple.com/xcode/resources/",
		),
		Tool::Xcode => (Vec::new(), "https://apps.apple.com/app/xcode/id497799835"),
		Tool::IosSimulator => (
			vec![Step::new("xcodebuild", &["-downloadPlatform", "iOS"])],
			"https://developer.apple.com/documentation/xcode/installing-additional-simulator-runtimes",
		),
		Tool::Java => {
			let steps = if mac {
				brew(&["install", "--cask", "temurin@17"])
			} else if windows {
				winget("EclipseAdoptium.Temurin.17.JDK", &[])
			} else {
				linux_packages([
					&["openjdk-17-jdk"],
					&["java-17-openjdk-devel"],
					&["jdk17-openjdk"],
					&["java-17-openjdk-devel"],
				])
			};

			(steps, "https://adoptium.net/temurin/releases/")
		}
		Tool::AndroidPackages => {
			let steps = match sdkmanager() {
				Some(manager) => vec![Step::new(
					manager.display().to_string(),
					&[
						"platform-tools",
						"platforms;android-36",
						"build-tools;36.0.0",
						"ndk;28.2.13676358",
						"emulator",
					],
				)],
				// SDK がまだなければ、SDK を含む Android Studio を導入する。
				None if mac => brew(&["install", "--cask", "android-studio"]),
				None if windows => winget("Google.AndroidStudio", &[]),
				None => Vec::new(),
			};

			(steps, "https://developer.android.com/studio")
		}
		Tool::AndroidEmulator => (
			Vec::new(),
			"https://developer.android.com/studio/run/managing-avds",
		),
		Tool::Browser => (Vec::new(), "https://www.google.com/chrome/"),
	};

	Plan { steps, url }
}

/// 不足の表示に、導入コマンドと入手先を添える。
pub fn describe(tool: Tool, root: &Path, source: &Path) {
	let plan = plan(tool, root, source);

	for step in &plan.steps {
		println!("  Install: {}", step.text());
	}

	println!("  Download: {}", plan.url);
}

/// `y` か `yes` のときだけ許可とする。
fn confirm(question: &str) -> bool {
	println!("{question}");

	let mut answer = String::new();

	io::stdin().lock().read_line(&mut answer).is_ok()
		&& matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// 道具ごとに許可を確認して導入する。コマンドを 1 つでも実行したら true。
///
/// 対話できない端末では、`--yes` がなければ何もしない。
pub fn offer(tools: &[Tool], root: &Path, source: &Path, yes: bool) -> bool {
	if !yes && !interactive() {
		return false;
	}

	let mut seen: Vec<Step> = Vec::new();
	let mut ran = false;

	for &tool in tools {
		// Rust の導入後に決まる内容があるので、直前に組み立てる。
		let Plan { steps, url } = plan(tool, root, source);

		if steps.is_empty() || steps.iter().all(|step| seen.contains(step)) {
			continue;
		}

		println!("\nThe following commands will install them:");

		for step in &steps {
			println!("  {}", step.text());
		}

		if yes || confirm("Run them? [y/N]") {
			ran = true;

			match steps.iter().find(|step| !step.run()) {
				Some(failed) => {
					println!("Installation failed: {}", failed.text());
					println!("  Download: {url}");
				}
				None => println!("Installed. If it is not picked up, reopen the terminal"),
			}

			refresh_path();
		} else {
			println!("Skipped. To install it yourself see {url}");
		}

		seen.extend(steps);
	}

	if ran {
		offer_path(yes);
	}

	ran
}

/// 利用者のホーム。
fn home() -> Option<PathBuf> {
	env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
		.filter(|value| !value.is_empty())
		.map(PathBuf::from)
}

/// 端末から使えると便利な、道具の置き場所。実在するものだけを返す。
fn tool_folders() -> Vec<PathBuf> {
	let cargo = env::var_os("CARGO_HOME")
		.map(PathBuf::from)
		.or_else(|| home().map(|home| home.join(".cargo")))
		.map(|folder| folder.join("bin"));
	// `cargo install` の出力先を変えている場合は、`ruvo` がそこに入る。
	let root = env::var_os("CARGO_INSTALL_ROOT").map(|folder| PathBuf::from(folder).join("bin"));
	let node = cfg!(windows)
		.then(|| env::var_os("ProgramFiles"))
		.flatten()
		.map(|folder| PathBuf::from(folder).join("nodejs"));
	let adb = crate::doctor::android_home().map(|folder| folder.join("platform-tools"));

	[cargo, root, node, adb]
		.into_iter()
		.flatten()
		.filter(|folder| folder.is_absolute() && folder.is_dir())
		.collect()
}

/// `path` の中に `folder` があるかを調べる。Windows は大文字と小文字を区別しない。
fn contains(path: &OsString, folder: &Path) -> bool {
	env::split_paths(path).any(|item| {
		if cfg!(windows) {
			item.as_os_str().eq_ignore_ascii_case(folder.as_os_str())
		} else {
			item == folder
		}
	})
}

/// 導入先が PATH になければ、このプロセスの中だけ加える。`main` の最初と、導入の直後にだけ呼ぶ。
pub fn refresh_path() {
	let current = env::var_os("PATH").unwrap_or_default();

	ORIGINAL_PATH.get_or_init(|| current.clone());

	let mut paths: Vec<PathBuf> = env::split_paths(&current).collect();
	let mut changed = false;

	// 利用者が選んだ道具を優先するため、末尾に加える。
	for folder in tool_folders() {
		if !contains(&current, &folder) {
			paths.push(folder);
			changed = true;
		}
	}

	if changed && let Ok(joined) = env::join_paths(paths) {
		// SAFETY: 呼ぶのは `main` の最初と導入の直後だけで、このプロセスはまだ他のスレッドを
		// 作っていないため、環境変数を同時に読む相手はいない。値は呼び出し中だけ借用する。
		unsafe { env::set_var("PATH", joined) };
	}
}

/// 利用者のシェルが読む設定ファイルと、そこに書く 1 行。
fn profile(folder: &Path) -> Option<(PathBuf, String)> {
	let home = home()?;
	let shell = env::var("SHELL").unwrap_or_default();
	let mut quoted = String::new();

	// 二重引用符の中で意味を持つ文字は、そのままの文字にする。
	for character in folder.to_str()?.chars() {
		if matches!(character, '\\' | '"' | '$' | '`') {
			quoted.push('\\');
		}

		quoted.push(character);
	}

	let export = format!("export PATH=\"$PATH:{quoted}\"");

	Some(
		match Path::new(&shell).file_name().and_then(|name| name.to_str()) {
			Some("zsh") => {
				let folder = env::var_os("ZDOTDIR").map(PathBuf::from).unwrap_or(home);

				(folder.join(".zshrc"), export)
			}
			Some("bash") if cfg!(target_os = "macos") => (home.join(".bash_profile"), export),
			Some("bash") => (home.join(".bashrc"), export),
			Some("fish") => (
				home.join(".config/fish/conf.d/ruvo.fish"),
				format!("fish_add_path --append \"{quoted}\""),
			),
			_ => (home.join(".profile"), export),
		},
	)
}

/// 設定ファイルに追加済みか。rustup は `.cargo/env` の読み込みを自分で書く。
fn configured(folder: &Path, target: &Path) -> bool {
	let Some(home) = home() else {
		return false;
	};
	let cargo = folder == home.join(".cargo/bin");
	let text = folder.display().to_string();
	let known = [
		".zshenv",
		".zprofile",
		".zshrc",
		".profile",
		".bashrc",
		".bash_profile",
		".config/fish/conf.d/rustup.fish",
	];

	known
		.iter()
		.map(|name| home.join(name))
		.chain([target.to_owned()])
		.filter_map(|file| fs::read_to_string(file).ok())
		.any(|body| {
			body.lines()
				.filter(|line| !line.trim_start().starts_with('#'))
				.any(|line| line.contains(&text) || (cargo && line.contains(".cargo/env")))
		})
}

/// 設定ファイルの末尾に 1 行を足す。既にある内容は変えない。
fn append(file: &Path, line: &str) -> io::Result<()> {
	if let Some(parent) = file.parent() {
		fs::create_dir_all(parent)?;
	}

	let mut output = fs::OpenOptions::new()
		.create(true)
		.append(true)
		.open(file)?;

	// 前の行に改行がなくても続けて書かないように、空行を先に置く。
	write!(output, "\n# Added by Ruvo\n{line}\n")
}

/// Windows の利用者の PATH に追加する。`setx` は長い値を切るので、レジストリを直接書く。
fn add_windows_path(folder: &Path) -> bool {
	// フォルダー名はコマンドに埋め込まず、環境変数で渡す。
	let script = "$key=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment',$true);\
		$old=[string]$key.GetValue('Path','','DoNotExpandEnvironmentNames');\
		if(($old -split ';') -notcontains $env:RUVO_ADD_PATH){\
		$new=(@($old.TrimEnd(';'),$env:RUVO_ADD_PATH) | Where-Object {$_}) -join ';';\
		$key.SetValue('Path',$new,'ExpandString');\
		[Environment]::SetEnvironmentVariable('RUVO_PATH_UPDATE','1','User');\
		[Environment]::SetEnvironmentVariable('RUVO_PATH_UPDATE',$null,'User')}";

	Command::new("powershell")
		.args(["-NoProfile", "-NonInteractive", "-Command", script])
		.env("RUVO_ADD_PATH", folder)
		.status()
		.is_ok_and(|status| status.success())
}

/// 端末の PATH にない道具の置き場所を、許可を得て次の端末から使えるようにする。
///
/// 対話できない端末では、`--yes` がなければ何もしない。
pub fn offer_path(yes: bool) {
	if !yes && !interactive() {
		return;
	}

	let Some(original) = ORIGINAL_PATH.get() else {
		return;
	};

	for folder in tool_folders() {
		if contains(original, &folder) {
			continue;
		}

		if cfg!(windows) {
			println!("\nAdding to PATH: {}", folder.display());

			if !(yes || confirm("Add it? [y/N]")) {
				continue;
			}

			if add_windows_path(&folder) {
				println!("Added. Reopen the terminal to use it");
			} else {
				println!("Could not add to PATH: {}", folder.display());
			}

			continue;
		}

		let Some((file, line)) = profile(&folder) else {
			continue;
		};

		if configured(&folder, &file) {
			continue;
		}

		println!("\nAdding to PATH: {}", folder.display());
		println!(
			"  The following line will be appended to {}",
			file.display()
		);
		println!("  {line}");

		if !(yes || confirm("Add it? [y/N]")) {
			continue;
		}

		match append(&file, &line) {
			Ok(()) => println!("Added. Reopen the terminal to use it"),
			Err(error) => println!("Could not add to PATH: {error}"),
		}
	}
}
