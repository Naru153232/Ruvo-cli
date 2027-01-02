//! iOS と macOS のアプリに、Swift のライブラリと、Info.plist の設定を入れる。
//!
//! ライブラリの中身は、iOS の OS 固有の機能 (連絡先、カレンダー、写真、センサー、
//! ライブアクティビティ、課金など) と、アプリのソースに書かれた Swift のコード。
//! アプリが使う SDK のモジュールに合わせて、Swift のファイルと利用目的の説明だけを選ぶ。
//! ライブラリは ruvo-native-apple が実行中に開く。署名はアプリ全体より前に行う。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use ruvo_compiler::{NativeLanguage, NativeModules};

use crate::native::{self, NativeCode, reuse, swift};
use crate::package::{CompiledApp, escape};

/// Swift の機能が使える最も古い iOS。ActivityKit などの新しい API は弱く結び付ける。
const IOS_VERSION: &str = "15.0";
/// Swift のコードを含むアプリが使える最も古い macOS。async を OS の機能だけで動かせる。
const MACOS_VERSION: &str = "12.0";

/// 機能の名前と、その Swift のファイル、型の名前。
const MODULES: [(&str, &[&str], &str); 15] = [
	("contacts", &["Contacts.swift"], "ContactsModule"),
	("calendar", &["Calendar.swift"], "CalendarModule"),
	("photos", &["Photos.swift"], "PhotosModule"),
	("motion", &["Motion.swift"], "MotionModule"),
	(
		"liveActivities",
		&[
			"LiveActivityAttributes.swift",
			"Actions.swift",
			"LiveActivities.swift",
		],
		"LiveActivitiesModule",
	),
	(
		"widgetActions",
		&[
			"LiveActivityAttributes.swift",
			"Actions.swift",
			"WidgetActions.swift",
		],
		"WidgetActionsModule",
	),
	("purchases", &["Purchases.swift"], "PurchasesModule"),
	("review", &["Review.swift"], "ReviewModule"),
	(
		"system",
		&["System.swift", "SystemShared.swift"],
		"SystemModule",
	),
	("background", &["Background.swift"], "BackgroundModule"),
	("push", &["Push.swift"], "PushModule"),
	("webView", &["WebView.swift"], "WebViewModule"),
	("pdf", &["PdfView.swift"], "PdfModule"),
	("quickLook", &["QuickLook.swift"], "QuickLookModule"),
	("appleSignIn", &["AppleSignIn.swift"], "AppleSignInModule"),
];

/// 画面に重ねる部品の名前、Swift のファイル、部品を作る型の名前。
///
/// 手続きも持つものは [`MODULES`] にもあり、同じファイルに両方の型を書く。
const VIEWS: [(&str, &str, &str); 7] = [
	("tabBar", "TabBar.swift", "RuvoTabBarBox"),
	("toolbar", "Toolbar.swift", "RuvoToolbarBox"),
	("symbol", "Symbol.swift", "RuvoSymbolBox"),
	("webView", "WebView.swift", "RuvoWebViewBox"),
	("map", "Map.swift", "RuvoMapBox"),
	("pdf", "PdfView.swift", "RuvoPdfBox"),
	("appleSignIn", "AppleSignIn.swift", "RuvoAppleSignInBox"),
];

/// 地図に今の位置を出す処理を入れる目印。機能の名前ではない。
///
/// 位置の API への参照があるだけで利用目的の説明を求められるので、位置を使うアプリに限る。
const MAP_LOCATION: &str = "mapLocation";

/// macOS にも実装がある機能。
const MACOS: [&str; 7] = [
	"background",
	"system",
	"photos",
	"symbol",
	"webView",
	"map",
	"pdf",
];

/// 開発用のアプリにも入れる機能。
///
/// ほかの機能は、Info.plist の申告、利用目的の説明、開発者ごとの権限のどれかが要る。
const DEVELOPMENT: [&str; 9] = [
	"tabBar",
	"toolbar",
	"symbol",
	"webView",
	"map",
	"pdf",
	"quickLook",
	"review",
	"system",
];

/// アプリが使う機能のうち、この OS に実装があるもの。
fn supported(used: NativeModules, location: bool, macos: bool) -> Vec<&'static str> {
	let mut names = used.names();

	names.retain(|name| !macos || MACOS.contains(name));

	if location && names.contains(&"map") {
		names.push(MAP_LOCATION);
	}

	names
}

/// 開発用のアプリに入れる機能。
fn developing(used: NativeModules, location: bool, macos: bool) -> Vec<&'static str> {
	let mut names = supported(used, location, macos);

	names.retain(|name| {
		DEVELOPMENT.contains(name) || *name == MAP_LOCATION || (macos && *name == "background")
	});
	names
}

/// 使う機能の Swift のファイルを、重ねずに順に並べる。
fn swift_files(names: &[&str], macos: bool) -> Vec<&'static str> {
	let modules = MODULES
		.iter()
		.filter(|(name, _, _)| names.contains(name))
		.flat_map(|(_, list, _)| list.iter().copied());
	let views = VIEWS
		.iter()
		.filter(|(name, _, _)| names.contains(name))
		.map(|(_, file, _)| *file);
	let mut files = Vec::new();

	for file in modules.chain(views) {
		// 共通ファイルを残し、UIKit に依存する実装だけを macOS 版に入れ替える。
		let file = match (macos, file) {
			(true, "System.swift") => "MacSystem.swift",
			(true, "Background.swift") => "MacBackground.swift",
			(true, "Symbol.swift") => "MacSymbol.swift",
			_ => file,
		};

		if !files.contains(&file) {
			files.push(file);
		}
	}

	files
}

/// 使う機能があれば、ライブラリを作って署名し、Info.plist に申告を書く。
pub(super) fn add(
	source: &Path,
	data: &CompiledApp,
	app: &Path,
	plist: &Path,
	macos: bool,
	device: bool,
) -> Result<()> {
	let names = supported(data.native, data.location, macos);
	let has_code = data.code.is_some_and(uses_swift);

	if !names.is_empty() || has_code {
		install(
			source,
			&names,
			data.code,
			device.then_some(data),
			app,
			macos,
		)?;
	}

	if !macos {
		for (key, value) in plist_values(data.identifier, &names) {
			set(plist, key, &value)?;
		}
	}

	for (key, value) in data.info_plist {
		// URL は register_links が Router の指定と合わせて登録済み。
		if key != "CFBundleURLTypes" {
			set(plist, key, value)?;
		}
	}

	Ok(())
}

/// アプリの Swift のコードがあるか。
fn uses_swift(code: &NativeCode) -> bool {
	!code.sources(&[NativeLanguage::Swift]).is_empty()
}

/// 開発用のアプリを複製し、アプリの Swift のコードと、使う SDK の機能を入れて署名し直す。
///
/// 使わないなら None を返し、共用のアプリをそのまま使う。
pub(super) fn develop(
	source: &Path,
	artifact: &Path,
	code: &NativeCode,
	macos: bool,
) -> Result<Option<PathBuf>> {
	let extra = if macos {
		&code.macos_info_plist
	} else {
		&code.ios_info_plist
	};
	let names = developing(code.modules, code.location, macos);
	let compiles = uses_swift(code) || !names.is_empty();

	// ウィジェットの確認は iOS シミュレーターだけ。
	let widgets = !macos && !code.widgets.is_empty();

	// 設定の項目かウィジェットだけでも、書き込んだ専用の開発用アプリを作る。
	if !compiles && extra.is_empty() && !widgets {
		return Ok(None);
	}

	let platform = if macos { "macos" } else { "ios" };
	let folder = code.cached(platform, &[NativeLanguage::Swift], artifact, |stage| {
		let app = stage.join("Ruvo.app");
		let plist = if macos {
			app.join("Contents/Info.plist")
		} else {
			app.join("Info.plist")
		};

		crate::cache::copy_artifact(artifact, &app)?;
		if compiles {
			install(source, &names, Some(code), None, &app, macos)?;
		}

		for (key, value) in extra {
			set(&plist, key, value)?;
		}

		if widgets {
			// 共用のアプリと同じ識別子の拡張機能にする。
			let extension = super::apple_widgets::Extension {
				identifier: "dev.ruvo.shell",
				bundle_id: "dev.ruvo.shell.widgets",
				minimum: IOS_VERSION,
				family: None,
				name: &code.name,
				version: "1.0",
				widgets: &code.widgets,
			};

			super::apple_widgets::install(
				source, &extension, &app, &plist, false, false, false, None,
			)?;
		}

		super::apple::sign(&app)
	})?;

	Ok(Some(folder.join("Ruvo.app")))
}

/// Info.plist の項目を一つ書く。
fn set(plist: &Path, key: &str, value: &Value) -> Result<()> {
	let mut command = Command::new("plutil");

	command.args(["-replace", key]);

	// 単独の文字列と真偽値は、JSON の文書としては受け付けない plutil がある。
	match value {
		Value::String(text) => command.args(["-string", text]),
		Value::Bool(flag) => command.args(["-bool", if *flag { "YES" } else { "NO" }]),
		Value::Number(number) => command.args([
			if number.is_f64() {
				"-float"
			} else {
				"-integer"
			},
			&number.to_string(),
		]),
		other => command.args(["-json", &other.to_string()]),
	};

	run(command.arg(plist))
}

/// ライブラリをアプリの Frameworks に作り、単独で署名する。実機向けなら `device` にアプリを渡す。
fn install(
	source: &Path,
	names: &[&str],
	code: Option<&NativeCode>,
	device: Option<&CompiledApp>,
	app: &Path,
	macos: bool,
) -> Result<()> {
	let folder = if macos {
		app.join("Contents/Frameworks")
	} else {
		app.join("Frameworks")
	};
	// App Store は Frameworks の直下の dylib を受け付けないので、実機向けは framework にする。
	let framework = folder.join("RuvoNative.framework");
	let library = if device.is_some() {
		framework.join("RuvoNative")
	} else {
		folder.join("libRuvoNative.dylib")
	};
	let work = tempfile::tempdir()?;
	let code = code.filter(|code| uses_swift(code));
	let sources = source.join("crates/ruvo-native-apple/swift");
	let mut constructors = Vec::new();
	let mut views = Vec::new();
	let mut files = Vec::new();
	// 同じ名前のファイルは一緒にコンパイルできないので、アプリのファイルと重ならない名前にする。
	let own = |name: &str| -> Result<PathBuf> {
		let copy = work.path().join(format!("_ruvo_{name}"));

		fs::copy(sources.join(name), &copy).with_context(|| format!("{name} does not exist"))?;
		Ok(copy)
	};

	files.push(own("Bridge.swift")?);

	for (_, _, kind) in MODULES.iter().filter(|(name, _, _)| names.contains(name)) {
		constructors.push(format!("{kind}()"));
	}

	for (name, _, kind) in VIEWS.iter().filter(|(name, _, _)| names.contains(name)) {
		views.push(format!("\"{name}\": {{ {kind}() }}"));
	}

	for file in swift_files(names, macos) {
		files.push(own(file)?);
	}

	if let Some(code) = code {
		let adapters = work.path().join("_ruvo_Adapters.swift");

		constructors.extend(swift::constructors(code));
		views.extend(swift::views(code));
		fs::write(&adapters, swift::adapters(code))?;
		files.push(adapters);
		files.push(own("Ruvo.swift")?);
		files.extend(code.files(NativeLanguage::Swift));
	}

	let registry = work.path().join("_ruvo_Registry.swift");

	fs::write(&registry, registry_source(&constructors, &views))?;
	files.push(registry);
	fs::create_dir_all(library.parent().unwrap_or(&folder))?;
	// WidgetKit、macOS、標準機能だけのライブラリにはアプリ固有のリンク指定を渡さない。
	let link = match code {
		Some(code) if !macos => native::ios_link::Link::load(code.root())?,
		_ => Default::default(),
	};

	// Swift のモジュールは元の SDK から読み、実行に必要なファイルだけを本体に置く。
	super::ios_frameworks::embed(&link.embedded, &folder, device.is_some())?;

	let minimum = device
		.and_then(|app| app.info_plist.get("MinimumOSVersion"))
		.and_then(Value::as_str)
		.unwrap_or(IOS_VERSION);
	compile(
		&files,
		macos,
		device.is_some(),
		names,
		&library,
		&link,
		minimum,
	)?;
	// ボタンの App Intent の一覧は、OS がアプリの直下から読む。署名より前に移す。
	let metadata = library
		.parent()
		.map(|folder| folder.join(super::apple_intents::METADATA));

	if let Some(metadata) = metadata.filter(|path| path.is_dir()) {
		crate::cache::copy_artifact(&metadata, &app.join(super::apple_intents::METADATA))?;
		fs::remove_dir_all(metadata)?;
	}

	if let Some(data) = device {
		fs::write(
			framework.join("Info.plist"),
			framework_info(data, "RuvoNative", minimum),
		)?;
	}

	run(Command::new("codesign")
		.args(["--force", "--sign", "-"])
		.arg(if device.is_some() {
			&framework
		} else {
			&library
		}))
}

/// 組み込む機能の一覧を返す Swift の関数を作る。
fn registry_source(constructors: &[String], views: &[String]) -> String {
	let list: String = constructors
		.iter()
		.map(|item| format!("\t\t{item},\n"))
		.collect();

	// 空の辞書は `[:]` と書く。
	let views = if views.is_empty() {
		"[:]".to_owned()
	} else {
		format!("[\n\t\t{},\n\t]", views.join(",\n\t\t"))
	};

	format!(
		"// アプリが使う OS 固有の機能の一覧。CLI が作る。\n\
		 func ruvoModules() -> [NativeModule] {{\n\
		 \treturn [\n{list}\t]\n}}\n\n\
		 func ruvoViews() -> [String: () -> ViewBox] {{\n\
		 \treturn {views}\n}}\n"
	)
}

/// 実機向けの framework の説明。
pub(super) fn framework_info(data: &CompiledApp, name: &str, minimum: &str) -> String {
	let identifier = format!("{}.{}", data.identifier, name.to_ascii_lowercase());
	let body: String = [
		("CFBundleIdentifier", identifier.as_str()),
		("CFBundleExecutable", name),
		("CFBundleName", name),
		("CFBundlePackageType", "FMWK"),
		("CFBundleInfoDictionaryVersion", "6.0"),
		("CFBundleShortVersionString", data.version),
		("CFBundleVersion", "1"),
		("MinimumOSVersion", minimum),
	]
	.iter()
	.map(|(key, value)| format!("\t<key>{key}</key><string>{}</string>\n", escape(value)))
	.collect();

	format!(
		"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
		 <plist version=\"1.0\">\n<dict>\n{body}\
		 \t<key>CFBundleSupportedPlatforms</key><array><string>iPhoneOS</string></array>\n\
		 </dict>\n</plist>\n"
	)
}

/// この Mac、シミュレーター、実機のどれか向けのライブラリを作る。
fn compile(
	files: &[PathBuf],
	macos: bool,
	device: bool,
	names: &[&str],
	library: &Path,
	link: &native::ios_link::Link,
	minimum: &str,
) -> Result<()> {
	let arch = if cfg!(target_arch = "aarch64") {
		"arm64"
	} else {
		"x86_64"
	};
	let (sdk, target) = if macos {
		("macosx", format!("{arch}-apple-macos{MACOS_VERSION}"))
	} else if device {
		("iphoneos", format!("arm64-apple-ios{minimum}"))
	} else {
		(
			"iphonesimulator",
			format!("{arch}-apple-ios{IOS_VERSION}-simulator"),
		)
	};
	let mut options: Vec<&str> = vec!["-O", "-target", &target, "-emit-library"];

	options.extend(["-parse-as-library", "-module-name", swift::MODULE]);

	if names.contains(&MAP_LOCATION) {
		options.extend(["-D", "RUVO_MAP_LOCATION"]);
	}

	let intents = !macos && (names.contains(&"liveActivities") || names.contains(&"widgetActions"));

	if intents {
		// iOS 16 より前の端末でも、ライブラリ全体は開けるようにする。
		options.extend(["-Xlinker", "-weak_framework", "-Xlinker", "ActivityKit"]);
		options.extend(["-Xlinker", "-weak_framework", "-Xlinker", "AppIntents"]);
	}

	if device {
		options.extend([
			"-Xlinker",
			"-install_name",
			"-Xlinker",
			"@rpath/RuvoNative.framework/RuvoNative",
		]);
	}

	let name = library.file_name().context("The library has no name")?;
	let folder = library
		.parent()
		.context("There is no place to put the library")?;
	let mut key = reuse::Key::new()?;

	key.apple(sdk)?;
	key.feed(options.join("\n"));
	key.feed(if intents { "intents" } else { "" });
	link.fingerprint(|part| key.feed(part));
	key.feed(name.as_encoded_bytes());

	for file in files {
		key.file(file)?;
	}

	reuse::reuse("swift", key, folder, |stage| {
		let mut command = Command::new("xcrun");

		command
			.args(["--sdk", sdk, "swiftc"])
			.args(&options)
			.args(&link.arguments)
			.arg("-o")
			.arg(stage.join(name))
			.args(files);
		let work = tempfile::tempdir()?;

		if intents {
			command.args(super::apple_intents::options(work.path())?);
		}

		native::compile(&mut command, "Install Xcode")?;

		if intents {
			super::apple_intents::extract(&super::apple_intents::Build {
				work: work.path(),
				sdk,
				triple: &target,
				module: swift::MODULE,
				sources: files,
				binary: &stage.join(name),
				output: stage,
			});
		}

		Ok(())
	})
}

/// 機能ごとの OS への申告。利用目的の説明は permissions.rs が書く。
fn plist_values(identifier: &str, names: &[&str]) -> Vec<(&'static str, Value)> {
	let mut values = Vec::new();
	let mut modes = Vec::new();
	let has = |name: &str| names.contains(&name);

	if has("liveActivities") {
		values.push(("NSSupportsLiveActivities", json!(true)));
	}

	if has("background") {
		values.push((
			"BGTaskSchedulerPermittedIdentifiers",
			json!([
				format!("{identifier}.refresh"),
				format!("{identifier}.processing")
			]),
		));
		modes.push("fetch");
		modes.push("processing");
	}

	if has("push") {
		modes.push("remote-notification");
	}

	if !modes.is_empty() {
		values.push(("UIBackgroundModes", json!(modes)));
	}

	values
}

/// コマンドを実行し、失敗したら出力を示す。
fn run(command: &mut Command) -> Result<()> {
	let program = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {program}. Install Xcode"))?;

	ensure!(
		result.status.success(),
		"Could not build the library for OS features ({program}): {}",
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 指定した SDK のモジュールだけを使うアプリ。
	fn used(modules: &[&str]) -> NativeModules {
		let mut found = NativeModules::default();

		for module in modules {
			found.mark(module);
		}

		found
	}

	/// 使うものの Swift だけを入れ、部品と手続きを持つファイルも一度だけ渡す。
	#[test]
	fn includes_only_the_used_swift() {
		let none = supported(used(&["ruvo/view"]), true, false);

		assert!(none.is_empty());

		let web = supported(used(&["ruvo/web-view"]), false, false);

		assert_eq!(web, ["webView"]);
		assert_eq!(swift_files(&web, false), ["WebView.swift"]);

		let all = used(&[
			"ruvo/web-view",
			"ruvo/map",
			"ruvo/pdf-view",
			"ruvo/preview",
			"ruvo/apple-sign-in",
		]);

		assert_eq!(
			swift_files(&supported(all, false, false), false),
			[
				"WebView.swift",
				"PdfView.swift",
				"QuickLook.swift",
				"AppleSignIn.swift",
				"Map.swift"
			]
		);
		assert_eq!(
			swift_files(&supported(all, false, true), true),
			["WebView.swift", "PdfView.swift", "Map.swift"]
		);
	}

	/// 開発版と配布版の両方で、端末情報を使うときだけ共通処理と各 OS の実装を選ぶ。
	#[test]
	fn system_uses_one_shared_source_and_one_platform_source() {
		let system = used(&["ruvo/system"]);

		for (macos, file) in [(false, "System.swift"), (true, "MacSystem.swift")] {
			let release = supported(system, false, macos);
			let development = developing(system, false, macos);

			for names in [release, development] {
				assert_eq!(swift_files(&names, macos), [file, "SystemShared.swift"]);
			}

			assert!(swift_files(&[], macos).is_empty());
		}
	}

	/// 地図の位置の処理は、地図と位置の両方を使うときだけ入れる。
	#[test]
	fn map_location_needs_both_modules() {
		let map = used(&["ruvo/map"]);

		assert_eq!(supported(map, false, false), ["map"]);
		assert_eq!(supported(map, true, false), ["map", MAP_LOCATION]);
		assert!(supported(used(&["ruvo/pdf-view"]), true, false) == ["pdf"]);
	}

	/// 開発用のアプリには、申告や権限のいらない機能だけを入れる。
	#[test]
	fn development_skips_modules_that_need_declarations() {
		let modules = used(&[
			"ruvo/symbol-view",
			"ruvo/contacts",
			"ruvo/web-view",
			"ruvo/apple-sign-in",
			"ruvo/background-tasks",
		]);

		assert_eq!(developing(modules, false, false), ["symbol", "webView"]);
		assert_eq!(
			developing(modules, false, true),
			["background", "symbol", "webView"]
		);
	}

	/// 一覧のファイルはすべてあり、機能の名前を二つの一覧で取り違えていない。
	#[test]
	fn listed_swift_files_exist() {
		let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ruvo-native-apple/swift");
		let modules = MODULES.iter().map(|&(name, _, kind)| (name, kind));
		let views = VIEWS.iter().map(|&(name, _, kind)| (name, kind));

		for (name, kind) in modules.chain(views) {
			assert!(
				ruvo_compiler::NativeModules::SDK
					.iter()
					.any(|(_, known)| *known == name)
			);

			for macos in [false, true] {
				if macos && !MACOS.contains(&name) {
					continue;
				}

				// 選ばれた全ファイルを読み、どれか一つに登録する型があることを確かめる。
				let files = swift_files(&[name], macos);
				let texts: Vec<_> = files
					.iter()
					.map(|file| fs::read_to_string(folder.join(file)).unwrap())
					.collect();
				let declaration = format!("class {kind}");

				assert!(
					texts.iter().any(|text| text.contains(&declaration)),
					"{files:?} {kind}"
				);
			}
		}
	}
}
