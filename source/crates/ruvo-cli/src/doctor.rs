//! 対象 OS に必要なツールと SDK を診断し、足りないものは許可を得て導入する。

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, ensure};
use serde_json::json;

use crate::install::{self, Tool};
use crate::platform::Platform;
use crate::project::has_typescript;

/// 診断コマンドの実行可否と終了コードを調べる。
fn available(program: &str, args: &[&str]) -> bool {
	Command::new(program)
		.args(args)
		.output()
		.is_ok_and(|out| out.status.success())
}

/// ホストのビルドと同じ版を調べるため、ソースがあればその場所で版を表示させる。
fn available_at(source: &Path, program: &str) -> bool {
	let mut command = Command::new(program);

	if source.is_dir() {
		command.current_dir(source);
	}

	command
		.arg("-V")
		.output()
		.is_ok_and(|out| out.status.success())
}

/// ユーザー指定の SDK を優先し、未指定時は OS 標準のパスを利用する。
pub fn android_home() -> Option<PathBuf> {
	env::var_os("ANDROID_HOME")
		.or_else(|| env::var_os("ANDROID_SDK_ROOT"))
		.filter(|path| !path.is_empty())
		.map(PathBuf::from)
		.or_else(|| {
			if cfg!(windows) {
				Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Android/Sdk"))
			} else {
				let path = if cfg!(target_os = "macos") {
					"Library/Android/sdk"
				} else {
					"Android/Sdk"
				};

				Some(PathBuf::from(env::var_os("HOME")?).join(path))
			}
		})
}

/// 対象を指定しない診断で調べる順。Linux と Windows は、その OS でだけ調べる。
const TARGETS: &[Platform] = &[
	Platform::Macos,
	Platform::Ios,
	Platform::Android,
	Platform::Web,
	#[cfg(target_os = "linux")]
	Platform::Linux,
	#[cfg(windows)]
	Platform::Windows,
];

/// 1 件の検査結果。
struct Check {
	/// 必要とする対象。すべての対象に必要なものは `common`。
	target: &'static str,
	name: &'static str,
	ok: bool,
	/// false のものは、足りなくても診断を失敗にしない。
	required: bool,
	reason: &'static str,
	hint: &'static str,
	/// 導入の手順がある道具。
	tool: Option<Tool>,
}

impl Check {
	/// 足りないと開発できない項目を作る。
	fn new(
		target: &'static str,
		name: &'static str,
		ok: bool,
		reason: &'static str,
		hint: &'static str,
	) -> Self {
		Self {
			target,
			name,
			ok,
			required: true,
			reason,
			hint,
			tool: None,
		}
	}

	/// 足りないときに導入できる道具を対応付ける。
	fn with(mut self, tool: Tool) -> Self {
		self.tool = Some(tool);
		self
	}
}

/// Apple の対象は macOS でだけ開発できる。
fn usable(target: Platform) -> bool {
	!matches!(target, Platform::Macos | Platform::Ios) || cfg!(target_os = "macos")
}

/// どの対象にも必要なツールを調べる。TypeScript はアプリ側を先に探す。
fn common_checks(root: &Path, source: &Path) -> Vec<Check> {
	vec![
		Check::new(
			"common",
			"Ruvo SDK",
			// 指定がなくソースもなければ、dev と build の前に取得する。
			source.join("packages/ruvo/src/index.ts").is_file() || source.as_os_str().is_empty(),
			"Includes the types and runtime code the app uses",
			"Unset RUVO_SOURCE and --source to download it automatically",
		),
		Check::new(
			"common",
			"Rust",
			available_at(source, "rustc"),
			"Used to compile the development host",
			"Install the stable Rust toolchain",
		)
		.with(Tool::Rust),
		Check::new(
			"common",
			"Cargo",
			available_at(source, "cargo"),
			"Used to build the development host",
			"Check that Cargo is on PATH",
		)
		.with(Tool::Rust),
		Check::new(
			"common",
			"Node.js",
			available("node", &["--version"]),
			"Used for type checking and npm packages",
			"Install Node.js 22 or later",
		)
		.with(Tool::Node),
		Check::new(
			"common",
			"TypeScript",
			// package.json にあれば、最初の実行で入る。
			has_typescript(root, source) || crate::deps::declares_typescript(root),
			"Used for type checking in check and build",
			"Run npm install in the app",
		)
		.with(Tool::TypeScript),
	]
}

/// Xcode の SDK を調べ、iOS はシミュレーターも調べる。
fn apple_checks(target: Platform, source: &Path, launch: bool) -> Vec<Check> {
	let name = target.name();
	let sdk = if target == Platform::Ios {
		"iphonesimulator"
	} else {
		"macosx"
	};
	let mut checks = vec![
		Check::new(
			name,
			"Apple SDK",
			available("xcrun", &["--sdk", sdk, "--show-sdk-path"]),
			"Used to compile for Apple operating systems",
			"Install Xcode and the target SDK on a Mac",
		)
		.with(if target == Platform::Ios {
			Tool::Xcode
		} else {
			Tool::CommandLineTools
		}),
	];

	if target != Platform::Ios {
		return checks;
	}

	let rust = if cfg!(target_arch = "aarch64") {
		"aarch64-apple-ios-sim"
	} else {
		"x86_64-apple-ios"
	};
	checks.push(
		Check::new(
			name,
			"Rust / iOS",
			rust_target(source, rust),
			"Compiles for the simulator CPU",
			"Run rustup target add in the Ruvo source to add the iOS simulator target for your host CPU",
		)
		.with(Tool::RustTarget(rust)),
	);

	if !launch {
		return checks;
	}

	let simulator = crate::devices::simulators().is_ok_and(|list| !list.is_empty());

	checks.push(
		Check::new(
			name,
			"iOS Simulator",
			simulator,
			"The device where ruvo dev ios launches the app",
			"Add an iOS simulator in Xcode",
		)
		.with(Tool::IosSimulator),
	);

	checks
}

/// SDK ディレクトリにインストール済みのツールがあるか調べる。
fn android_checks(source: &Path, launch: bool) -> Vec<Check> {
	let root = android_home().unwrap_or_default();
	let adb = if cfg!(windows) {
		"platform-tools/adb.exe"
	} else {
		"platform-tools/adb"
	};
	let ndk = root.join("ndk").read_dir().is_ok_and(|mut items| {
		items.any(|entry| entry.is_ok_and(|e| e.path().join("source.properties").is_file()))
	});
	let abi = if cfg!(target_arch = "aarch64") {
		ruvo_android_package::Abi::Arm64
	} else {
		ruvo_android_package::Abi::X86_64
	};
	let check = |name, ok, reason, hint| Check::new("android", name, ok, reason, hint);

	let mut checks = vec![
		check(
			"Rust / Android",
			rust_target(source, abi.rust_target()),
			"Compiles for the virtual device CPU",
			"Run rustup target add in the Ruvo source to add the Android target for your virtual device CPU",
		)
		.with(Tool::RustTarget(abi.rust_target())),
		check(
			"Android build-tools",
			ruvo_android_package::AndroidSdk::find().is_ok(),
			"Used to create and sign the APK",
			"Check the location and version of the JDK, SDK platform, build-tools and NDK",
		)
		.with(Tool::AndroidPackages),
		check(
			"Java",
			available("java", &["-version"]),
			"Compiles the Java code of the Android host",
			"Install a JDK and set JAVA_HOME",
		)
		.with(Tool::Java),
		check(
			"Android SDK / adb",
			root.join(adb).is_file(),
			"Used to install and launch on devices",
			"Set ANDROID_HOME to the Android SDK location",
		)
		.with(Tool::AndroidPackages),
		check(
			"Android NDK",
			ndk,
			"Links Rust code for Android",
			"Add NDK (Side by side) in SDK Manager",
		)
		.with(Tool::AndroidPackages),
	];

	if launch {
		checks.push(
			check(
				"Android Emulator",
				crate::devices::avd_names().is_ok_and(|items| !items.is_empty()),
				"The device where ruvo dev android launches the app",
				"Create a virtual device with API 26 or later in Android Studio's Device Manager",
			)
			.with(Tool::AndroidEmulator),
		);
	}

	checks
}

/// 開発画面を表示できるブラウザがインストールされているかを調べる。
fn has_browser() -> bool {
	if cfg!(target_os = "macos") {
		let apps = ["Safari", "Google Chrome", "Firefox", "Microsoft Edge"];
		let user = env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
		let folders: Vec<PathBuf> = user
			.into_iter()
			.chain([PathBuf::from("/Applications")])
			.collect();

		return folders.iter().any(|folder| {
			apps.iter()
				.any(|app| folder.join(format!("{app}.app")).is_dir())
		});
	}

	if cfg!(windows) {
		let programs = [
			"Google/Chrome/Application/chrome.exe",
			"Microsoft/Edge/Application/msedge.exe",
			"Mozilla Firefox/firefox.exe",
		];

		return ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
			.iter()
			.filter_map(env::var_os)
			.any(|folder| {
				programs
					.iter()
					.any(|program| Path::new(&folder).join(program).is_file())
			});
	}

	let names = [
		"google-chrome",
		"google-chrome-stable",
		"chromium",
		"chromium-browser",
		"firefox",
		"microsoft-edge",
	];

	env::var_os("PATH").is_some_and(|path| {
		env::split_paths(&path).any(|folder| names.iter().any(|name| folder.join(name).is_file()))
	})
}

/// Web は wasm の標準ライブラリを必須とし、ブラウザは案内だけにする。
fn web_checks(source: &Path) -> Vec<Check> {
	let browser = Check::new(
		"web",
		"Web Browser",
		has_browser(),
		"Displays the ruvo dev web page",
		"Install a browser such as Chrome. If you have one, open the URL from ruvo dev web --no-open",
	)
	.with(Tool::Browser);

	vec![
		Check::new(
			"web",
			"WebAssembly",
			rust_target(source, "wasm32-unknown-unknown"),
			"The web host is compiled to WebAssembly",
			"Run rustup target add wasm32-unknown-unknown in the Ruvo source",
		)
		.with(Tool::RustTarget("wasm32-unknown-unknown")),
		Check {
			required: false,
			..browser
		},
	]
}

/// ウィンドウの接続部分は実行時に読み込むので、ビルドには C のコンパイラーだけを必須とする。
fn linux_checks() -> Vec<Check> {
	if !cfg!(target_os = "linux") {
		return vec![Check::new(
			"linux",
			"OS",
			false,
			"The Linux host can only be built and run on Linux",
			"Not available on this OS. Diagnose on Linux",
		)];
	}

	let connected = ["WAYLAND_DISPLAY", "DISPLAY"]
		.iter()
		.any(|name| env::var_os(name).is_some_and(|value| !value.is_empty()));
	let screen = Check::new(
		"linux",
		"Wayland / X11",
		connected,
		"ruvo dev linux shows a window",
		"Run from a terminal logged in to a desktop session",
	);

	vec![
		Check::new(
			"linux",
			"C compiler",
			available("cc", &["--version"]),
			"Compiles the QuickJS JavaScript engine",
			"Install gcc or clang. On Debian and Ubuntu they are in build-essential",
		)
		.with(Tool::CCompiler),
		Check {
			required: false,
			..screen
		},
	]
}

/// Windows のホストは MSVC でビルドする。Windows 上での動作はまだ確認していない。
fn windows_checks() -> Vec<Check> {
	if !cfg!(windows) {
		return vec![Check::new(
			"windows",
			"OS",
			false,
			"The Windows host can only be built and run on Windows",
			"Not available on this OS. Diagnose on Windows",
		)];
	}

	vec![Check::new(
		"windows",
		"MSVC and Windows SDK",
		has_msvc(),
		"Builds the host and QuickJS with the MSVC linker",
		"Install \"Desktop development with C++\" from Visual Studio Build Tools and run from a developer terminal",
	)
	.with(Tool::Msvc)]
}

/// Visual Studio は PATH に入らないので、Rust と同じ方法でリンカーを探す。
#[cfg(windows)]
fn has_msvc() -> bool {
	let target = if cfg!(target_arch = "aarch64") {
		"aarch64-pc-windows-msvc"
	} else {
		"x86_64-pc-windows-msvc"
	};

	find_msvc_tools::find_tool(target, "link.exe").is_some()
}

/// Windows 以外では使わない。
#[cfg(not(windows))]
fn has_msvc() -> bool {
	false
}

/// 1 つの対象に固有の項目を調べる。`launch` が false なら、起動先の端末は調べない。
fn target_checks(target: Platform, source: &Path, launch: bool) -> Vec<Check> {
	if !usable(target) {
		return vec![Check::new(
			target.name(),
			"OS",
			false,
			"Xcode and Apple SDKs are only available on macOS",
			"Not available on this OS. Diagnose on a Mac",
		)];
	}

	match target {
		Platform::Ios | Platform::Macos => apple_checks(target, source, launch),
		Platform::Android => android_checks(source, launch),
		Platform::Web => web_checks(source),
		Platform::Linux => linux_checks(),
		Platform::Windows => windows_checks(),
		Platform::Headless => Vec::new(),
	}
}

/// 足りない項目を、理由と直し方を付けて表示する。
fn print_check(check: &Check, root: &Path, source: &Path) {
	if check.ok {
		println!("✓ {}", check.name);
		return;
	}

	let optional = if check.required { "" } else { " (optional)" };

	println!("✗ {}{optional}", check.name);
	println!("  Reason: {}", check.reason);
	println!("  Fix: {}", check.hint);

	if let Some(tool) = check.tool {
		install::describe(tool, root, source);
	}
}

/// 足りない道具を順に導入するか尋ねる。導入を 1 つでも実行したら true。
fn offer(checks: &[&Check], root: &Path, source: &Path, yes: bool) -> bool {
	let tools: Vec<Tool> = checks
		.iter()
		.filter(|check| !check.ok)
		.filter_map(|check| check.tool)
		.collect();

	install::offer(&tools, root, source, yes)
}

/// 開発やビルドの前に、足りない必須の道具があれば導入を尋ねる。
///
/// 対話できる端末か `--yes` のときだけ調べる。断られても中止せず、後の処理のエラーに任せる。
pub fn ensure_tools(root: &Path, source: &Path, platforms: &[Platform], rust: bool, yes: bool) {
	if !yes && !install::interactive() {
		return;
	}

	let mut checks = common_checks(root, source);

	if !rust {
		checks.retain(|check| check.tool != Some(Tool::Rust));
	}

	for &platform in platforms.iter().filter(|platform| usable(**platform)) {
		checks.extend(target_checks(platform, source, false));
	}

	let missing: Vec<&Check> = checks
		.iter()
		.filter(|check| !check.ok && check.required && check.tool.is_some())
		.collect();

	if !missing.is_empty() {
		for check in &missing {
			println!("✗ {}", check.name);
			println!("  Reason: {}", check.reason);
		}

		offer(&missing, root, source, yes);
	}
}

/// 作成直後の案内。この OS で使える対象の不足だけを表示し、失敗にはしない。
pub fn report_missing(root: &Path, source: &Path) {
	let mut checks = common_checks(root, source);

	for target in TARGETS.iter().copied().filter(|target| usable(*target)) {
		checks.extend(target_checks(target, source, true));
	}

	let mut heading = "";

	for check in checks.iter().filter(|check| !check.ok) {
		if check.target != heading {
			heading = check.target;
			println!("Missing development tools • {heading}");
		}

		print_check(check, root, source);
	}

	if checks.iter().any(|check| !check.ok && check.tool.is_some()) {
		println!("\nRun ruvo doctor to install what is missing, with your permission");
	}
}

/// すべての項目を出力してから、必要なものが足りなければ失敗を返す。
///
/// 対象を省略した場合はすべての対象を調べる。失敗にするのは共通の項目と、
/// この OS で標準の起動先 (Mac は macOS、ほかは Web) の不足だけとする。
pub fn run(source: &Path, platform: Option<Platform>, machine: bool, yes: bool) -> Result<()> {
	let host = crate::platform::host_platform();
	let targets = match platform {
		Some(target) => vec![target],
		None => TARGETS.to_vec(),
	};
	let collect = || {
		let mut checks = common_checks(Path::new("."), source);

		for &target in &targets {
			checks.extend(target_checks(target, source, true));
		}

		checks
	};
	let mut checks = collect();

	let title = platform.map_or("all", Platform::name);

	if machine {
		let rows: Vec<_> = checks
			.iter()
			.map(|check| {
				json!({
					"name": check.name,
					"target": check.target,
					"ok": check.ok,
					"required": check.required,
					"reason": check.reason,
					"hint": if check.ok { "" } else { check.hint },
					"install": install_text(check, source),
					"url": check.tool.filter(|_| !check.ok).map(|tool| install::plan(tool, Path::new("."), source).url),
				})
			})
			.collect();

		println!("{}", json!({"target": title, "checks": rows}));
	} else {
		println!("Ruvo Doctor • {title}");

		let mut heading = "common";

		for check in &checks {
			if check.target != heading {
				heading = check.target;
				println!("\n[{heading}]");
			}

			print_check(check, Path::new("."), source);
		}
	}

	let counted = |check: &Check| {
		platform.is_some() || check.target == "common" || check.target == host.name()
	};

	// 対象を省いたときに尋ねすぎないように、失敗の扱いになる範囲だけ導入する。
	if !machine {
		let wanted: Vec<&Check> = checks.iter().filter(|check| counted(check)).collect();

		// 導入した場合は `offer` の中で PATH も確認するので、ここでは重ねて尋ねない。
		if !offer(&wanted, Path::new("."), source, yes) {
			install::offer_path(yes);
		} else {
			checks = collect();
			println!("\nChecked again after installing");

			for check in &checks {
				print_check(check, Path::new("."), source);
			}
		}
	}

	let failed = checks
		.iter()
		.any(|check| counted(check) && check.required && !check.ok);

	ensure!(!failed, "Check the missing development tools");

	Ok(())
}

/// JSON で返す導入コマンド。
fn install_text(check: &Check, source: &Path) -> Vec<String> {
	check
		.tool
		.filter(|_| !check.ok)
		.map(|tool| {
			install::plan(tool, Path::new("."), source)
				.steps
				.iter()
				.map(install::Step::text)
				.collect()
		})
		.unwrap_or_default()
}

/// rustup を使っていない環境でも標準ライブラリの存在を検出する。
/// ホストのビルドと同じ版を調べるため、`source` の場所で rustc を呼ぶ。
fn rust_target(source: &Path, target: &str) -> bool {
	let mut command = Command::new("rustc");

	if source.is_dir() {
		command.current_dir(source);
	}

	command
		.args(["--target", target, "--print", "target-libdir"])
		.output()
		.is_ok_and(|out| {
			out.status.success() && Path::new(String::from_utf8_lossy(&out.stdout).trim()).is_dir()
		})
}
