//! macOS と iOS の配布版に、ウィジェットの拡張機能と、描き直しを頼むライブラリを入れる。
//!
//! WidgetKit は Swift からしか使えないため、ウィジェットを持つアプリだけを `swiftc` で変換する。
//! 署名は内側から行うので、アプリ全体の署名より前に呼ぶ。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::config::{Widget, WidgetSize};
use crate::native::reuse;
use crate::package::{CompiledApp, escape};

/// 拡張機能と、その中の実行ファイルの名前。
const EXTENSION: &str = "RuvoWidgets";
/// SwiftUI の `WidgetBundle` が、1 つの一覧で受け取れる数。
const GROUP: usize = 10;
/// 表示の計算に使う SwiftUI の Layout が使える、最も古い版。
const IOS_VERSION: &str = "16.0";
const MACOS_VERSION: &str = "13.0";
/// ライブアクティビティの表示に使う ActivityContent が使える、最も古い iOS。
const LIVE_ACTIVITY_VERSION: &str = "16.2";
/// ウィジェットの表示側のソース。
const SOURCES: [&str; 3] = ["Element.swift", "FlexLayout.swift", "WidgetViews.swift"];
/// ライブアクティビティの表示。ruvo-native-apple の swift フォルダーにあり、型をアプリと共有する。
const LIVE_SOURCES: [&str; 2] = ["LiveActivityAttributes.swift", "LiveActivityViews.swift"];

/// 変換先の SDK と対象。
struct Target {
	sdk: &'static str,
	triple: String,
}

/// 拡張機能を入れる相手の名前と、一覧に出すウィジェット。
pub(super) struct Extension<'a> {
	pub identifier: &'a str,
	pub name: &'a str,
	pub version: &'a str,
	pub widgets: &'a [Widget],
}

/// ウィジェットがあれば、ライブラリと拡張機能を作って署名し、本体に名前の一覧を書く。
pub(super) fn add(
	source: &Path,
	data: &CompiledApp,
	app: &Path,
	plist: &Path,
	macos: bool,
	device: bool,
) -> Result<()> {
	// ライブアクティビティの表示も同じ拡張機能に入れる。ActivityKit は iOS だけ。
	let live = !macos && data.native.live_activities;

	let extension = Extension {
		identifier: data.identifier,
		name: data.name,
		version: data.version,
		widgets: data.widgets,
	};

	if data.widgets.is_empty() && !live {
		return Ok(());
	}

	let framework = device.then_some(data);

	install(source, &extension, app, plist, macos, live, framework)
}

/// ライブラリと拡張機能を作る。実機向けなら `device` にアプリを渡す。
pub(super) fn install(
	source: &Path,
	data: &Extension,
	app: &Path,
	plist: &Path,
	macos: bool,
	live: bool,
	device: Option<&CompiledApp>,
) -> Result<()> {
	let swift = source.join("crates/ruvo-widgets-apple/swift");
	let native = source.join("crates/ruvo-native-apple/swift");
	let contents = if macos {
		app.join("Contents")
	} else {
		app.to_path_buf()
	};
	let target = target(macos, live, device.is_some());
	// App Store は Frameworks の直下の dylib を受け付けないので、実機向けは framework にする。
	let framework = contents.join("Frameworks/RuvoWidgets.framework");
	let library = if device.is_some() {
		framework.join("RuvoWidgets")
	} else {
		contents.join("Frameworks/libRuvoWidgets.dylib")
	};
	let appex = contents.join("PlugIns").join(format!("{EXTENSION}.appex"));

	compile_library(&target, &swift, &library, device.is_some())?;

	if let Some(app) = device {
		fs::write(
			framework.join("Info.plist"),
			super::apple_native::framework_info(app, "RuvoWidgets"),
		)?;
		sign(&framework, None)?;
	} else {
		sign(&library, None)?;
	}

	let work = tempfile::tempdir()?;

	build_extension(
		&target,
		&swift,
		&native,
		data,
		&appex,
		work.path(),
		macos,
		live,
	)?;
	let entitlements = macos.then(|| work.path().join("widgets.entitlements"));

	if let Some(path) = &entitlements {
		fs::write(path, sandbox(data.identifier))?;
	}

	sign(&appex, entitlements.as_deref())?;
	let names: Vec<_> = data.widgets.iter().map(|widget| &widget.name).collect();
	let names = serde_json::to_string(&names)?;

	run(Command::new("plutil")
		.args(["-replace", "RuvoWidgets", "-json", &names])
		.arg(plist))
}

/// 確認用はこの Mac の CPU に合わせ、配布用の iOS は実機向けにする。
fn target(macos: bool, live: bool, device: bool) -> Target {
	let arch = if cfg!(target_arch = "aarch64") {
		"arm64"
	} else {
		"x86_64"
	};

	if macos {
		Target {
			sdk: "macosx",
			triple: format!("{arch}-apple-macos{MACOS_VERSION}"),
		}
	} else if device {
		Target {
			sdk: "iphoneos",
			triple: format!("arm64-apple-ios{}", ios_version(live)),
		}
	} else {
		Target {
			sdk: "iphonesimulator",
			triple: format!("{arch}-apple-ios{}-simulator", ios_version(live)),
		}
	}
}

/// 拡張機能の最低の iOS。ライブアクティビティを入れるときは上げる。
fn ios_version(live: bool) -> &'static str {
	if live {
		LIVE_ACTIVITY_VERSION
	} else {
		IOS_VERSION
	}
}

/// 共通の指定を持つ `swiftc` を作る。
fn swiftc(target: &Target) -> Command {
	let mut command = Command::new("xcrun");

	command.args([
		"--sdk",
		target.sdk,
		"swiftc",
		"-O",
		"-target",
		&target.triple,
	]);
	command
}

/// アプリの本体が実行中に開く、描き直しの依頼を作る。
fn compile_library(target: &Target, swift: &Path, library: &Path, device: bool) -> Result<()> {
	if let Some(folder) = library.parent() {
		fs::create_dir_all(folder)?;
	}

	let mut options = Vec::new();

	if device {
		options.extend([
			"-Xlinker",
			"-install_name",
			"-Xlinker",
			"@rpath/RuvoWidgets.framework/RuvoWidgets",
		]);
	}

	options.extend(["-emit-library", "-parse-as-library"]);
	options.extend(["-module-name", "RuvoWidgetsBridge"]);

	cached_swiftc(target, &options, &[swift.join("Reload.swift")], library)
}

/// 同じ対象、指定、ソースで作った結果があれば使い回す。署名はコピーした後に行う。
fn cached_swiftc(
	target: &Target,
	options: &[&str],
	files: &[PathBuf],
	output: &Path,
) -> Result<()> {
	let name = output.file_name().context("出力の名前がありません")?;
	let folder = output.parent().context("出力の置き場所がありません")?;
	let mut key = reuse::Key::new()?;

	key.apple(target.sdk)?;
	key.feed(&target.triple);
	key.feed(options.join("\n"));
	key.feed(name.as_encoded_bytes());

	for file in files {
		key.file(file)?;
	}

	reuse::reuse("swift-widgets", key, folder, |stage| {
		run(swiftc(target)
			.args(options)
			.arg("-o")
			.arg(stage.join(name))
			.args(files))
	})
}

/// 設定の一覧を持つ入口を作り、表示側と合わせて `.appex` にする。
#[allow(clippy::too_many_arguments)]
fn build_extension(
	target: &Target,
	swift: &Path,
	native: &Path,
	data: &Extension,
	appex: &Path,
	work: &Path,
	macos: bool,
	live: bool,
) -> Result<()> {
	let (contents, bin) = if macos {
		(appex.join("Contents"), appex.join("Contents/MacOS"))
	} else {
		(appex.to_path_buf(), appex.to_path_buf())
	};

	fs::create_dir_all(&bin)?;
	let entry = work.join("RuvoWidgetBundle.swift");

	fs::write(&entry, entry_source(data.widgets, data.name, live))?;
	let mut options = vec!["-parse-as-library", "-application-extension"];

	options.extend(["-module-name", EXTENSION]);
	// 拡張機能は、OS の受け口から始める。
	options.extend(["-Xlinker", "-e", "-Xlinker", "_NSExtensionMain"]);
	let mut files = vec![entry];

	files.extend(SOURCES.iter().map(|name| swift.join(name)));

	if live {
		files.extend(LIVE_SOURCES.iter().map(|name| native.join(name)));
	}

	cached_swiftc(target, &options, &files, &bin.join(EXTENSION))?;
	fs::write(contents.join("Info.plist"), info(data, macos, live))?;
	Ok(())
}

/// 設定ファイルの一覧を、WidgetKit の入口にする。
fn entry_source(widgets: &[Widget], application: &str, live: bool) -> String {
	let application = literal(application);
	let mut items = Vec::new();
	let mut types = String::new();

	for (index, widget) in widgets.iter().enumerate() {
		let family = match widget.size {
			WidgetSize::Small => "systemSmall",
			WidgetSize::Medium => "systemMedium",
			WidgetSize::Large => "systemLarge",
		};
		let (name, title) = (literal(&widget.name), literal(&widget.title));

		items.push(format!("Widget{index}()"));
		types.push_str(&format!(
			"\nstruct Widget{index}: Widget {{\n\
			 \tvar body: some WidgetConfiguration {{\n\
			 \t\tmakeWidget(\n\
			 \t\t\t{name}, title: {title}, family: .{family}, application: {application})\n\
			 \t}}\n}}\n"
		));
	}

	if live {
		items.push("RuvoLiveActivity()".into());
	}

	let mut groups = 0;

	// 一覧に書ける数を超えたら、小さな一覧に分けて、その一覧を並べる。収まるまで繰り返す。
	while items.len() > GROUP {
		items = items
			.chunks(GROUP)
			.map(|chunk| {
				let name = format!("WidgetGroup{groups}");

				groups += 1;
				types.push_str(&format!(
					"\nstruct {name}: WidgetBundle {{\n\tvar body: some Widget {{\n{}\t}}\n}}\n",
					lines(chunk)
				));
				format!("{name}().body")
			})
			.collect();
	}

	let list = lines(&items);

	format!(
		"// 設定ファイルから作った、ウィジェットの一覧。\n\
		 import SwiftUI\nimport WidgetKit\n\n\
		 @main\nstruct RuvoWidgetBundle: WidgetBundle {{\n\
		 \tvar body: some Widget {{\n{list}\t}}\n}}\n{types}"
	)
}

/// 一覧の中身を 1 行ずつ書く。
fn lines(items: &[String]) -> String {
	items.iter().map(|item| format!("\t\t{item}\n")).collect()
}

/// Swift の文字列にする。制御文字は、設定の検査で除いてある。
fn literal(text: &str) -> String {
	format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// XML の plist の外枠を付ける。
fn plist_document(body: &str) -> String {
	format!(
		"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
		 <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
		 \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
		 <plist version=\"1.0\">\n<dict>\n{body}</dict>\n</plist>\n"
	)
}

/// 拡張機能の Info.plist。識別子は、本体の識別子に `.widgets` を付ける。
fn info(data: &Extension, macos: bool, live: bool) -> String {
	let identifier = format!("{}.widgets", data.identifier);
	let values = [
		("CFBundleIdentifier", identifier.as_str()),
		("CFBundleExecutable", EXTENSION),
		("CFBundleName", data.name),
		("CFBundleDisplayName", data.name),
		("CFBundlePackageType", "XPC!"),
		("CFBundleInfoDictionaryVersion", "6.0"),
		("CFBundleShortVersionString", data.version),
		("CFBundleVersion", "1"),
	];
	let mut body: String = values
		.iter()
		.map(|(key, value)| format!("\t<key>{key}</key><string>{}</string>\n", escape(value)))
		.collect();

	if macos {
		body.push_str(&format!(
			"\t<key>LSMinimumSystemVersion</key><string>{MACOS_VERSION}</string>\n\
			 \t<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>\n"
		));
	} else {
		body.push_str(&format!(
			"\t<key>MinimumOSVersion</key><string>{}</string>\n\
			 \t<key>CFBundleSupportedPlatforms</key>\
			 <array><string>iPhoneSimulator</string></array>\n\
			 \t<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>\n",
			ios_version(live)
		));
	}

	body.push_str(
		"\t<key>NSExtension</key>\n\t<dict>\n\
		 \t\t<key>NSExtensionPointIdentifier</key>\
		 <string>com.apple.widgetkit-extension</string>\n\
		 \t</dict>\n",
	);
	plist_document(&body)
}

/// macOS の拡張機能はサンドボックスが必須。このアプリの表示データの読み取りだけを足す。
fn sandbox(identifier: &str) -> String {
	plist_document(&format!(
		"\t<key>com.apple.security.app-sandbox</key><true/>\n\
		 \t<key>com.apple.security.temporary-exception.files.home-relative-path.read-only</key>\n\
		 \t<array><string>/Library/Application Support/dev.ruvo.widgets/{}/</string></array>\n",
		escape(identifier)
	))
}

/// この Mac での確認用にアドホック署名する。
fn sign(path: &Path, entitlements: Option<&Path>) -> Result<()> {
	let mut command = Command::new("codesign");

	command.args(["--force", "--sign", "-"]);

	if let Some(entitlements) = entitlements {
		command.arg("--entitlements").arg(entitlements);
	}

	run(command.arg(path))
}

/// コマンドを実行し、失敗したら出力を示す。
fn run(command: &mut Command) -> Result<()> {
	let program = command.get_program().to_string_lossy().into_owned();
	let result = command
		.output()
		.with_context(|| format!("Cannot run {program}. Install Xcode"))?;

	ensure!(
		result.status.success(),
		"Failed to create the widget ({program}): {}",
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 1 つの一覧に 10 個を超えて並べず、すべてのウィジェットを一度ずつ登録する。
	#[test]
	fn splits_long_lists_into_groups() {
		for count in [1, 10, 11, 120] {
			let widgets: Vec<_> = (0..count)
				.map(|index| Widget {
					name: format!("w-{index}"),
					title: "今日".into(),
					size: WidgetSize::Small,
				})
				.collect();
			let source = entry_source(&widgets, "app", true);

			for body in source.split("var body: some Widget {\n").skip(1) {
				let items = body.split("\t}\n").next().unwrap().lines().count();

				assert!((1..=GROUP).contains(&items), "{count}: {items}");
			}

			for index in 0..count {
				assert_eq!(source.matches(&format!("\tWidget{index}()\n")).count(), 1);
			}

			assert_eq!(source.matches("RuvoLiveActivity()").count(), 1);
			assert_eq!(source.contains("WidgetGroup0().body"), count >= GROUP);
		}
	}
}
