//! アプリが選んだ iOS の動的フレームワークを、本体の Frameworks にだけ組み込む。
//! 配布物の出所はアプリ側で確認する。ここでは対象と読み込み名を調べ、コピーだけに署名する。

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

/// 実機とシミュレーターで同じ CPU でも対象 OS は異なる。両方を照合する。
pub(super) fn embed(frameworks: &[PathBuf], folder: &Path, device: bool) -> Result<()> {
	let arch = if device || cfg!(target_arch = "aarch64") {
		"arm64"
	} else {
		"x86_64"
	};
	let mut ids = BTreeSet::new();

	for source in frameworks {
		let name = source
			.file_stem()
			.and_then(|s| s.to_str())
			.context("Invalid framework name")?;
		let dest = folder.join(format!("{name}.framework"));
		let id = identifier(source, name)
			.with_context(|| format!("Invalid {name}.framework/Info.plist"))?;
		ensure!(
			ids.insert(id.to_ascii_lowercase()),
			"Duplicate framework bundle ID: {id}"
		);
		ensure!(!dest.try_exists()?, "Framework already exists: {name}");
		fs::create_dir(&dest)?;

		let binary = dest.join(name);
		copy_binary(&source.join(name), &binary, arch)?;
		check_binary(&binary, name, device)
			.with_context(|| format!("Cannot embed {name}.framework for {arch}"))?;
		copy_resources(source, &dest, Some(name))?;

		// 開発用の仮署名。実機版は本体の署名・書き出し時に同じチームで署名し直す。
		super::apple::sign(&dest)?;
	}
	Ok(())
}

/// 名前とファイルの対応を調べ、別の実行ファイルやアプリ用のバンドルを拒む。
fn identifier(source: &Path, name: &str) -> Result<String> {
	let plist = source.join("Info.plist");
	let read = |key: &str| {
		output(
			Command::new("plutil")
				.args(["-extract", key, "raw", "-o", "-"])
				.arg(&plist),
		)
	};
	ensure!(
		read("CFBundlePackageType")? == "FMWK",
		"Expected a framework bundle"
	);
	ensure!(
		read("CFBundleExecutable")? == name,
		"Expected executable {name}"
	);
	let id = read("CFBundleIdentifier")?;
	ensure!(
		id.split('.')
			.all(|part| !part.is_empty()
				&& part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
		"Invalid CFBundleIdentifier"
	);
	Ok(id)
}

/// 複数 CPU を含むバイナリからは、アプリが実際に使う部分だけを取り出す。
fn copy_binary(source: &Path, dest: &Path, arch: &str) -> Result<()> {
	let list = output(Command::new("xcrun").args(["lipo", "-archs"]).arg(source))?;
	ensure!(
		list.split_whitespace().any(|v| v == arch),
		"{} does not contain {arch}",
		source.display()
	);
	if list == arch {
		copy_file(source, dest)?;
	} else {
		output(
			Command::new("xcrun")
				.arg("lipo")
				.arg(source)
				.args(["-thin", arch, "-output"])
				.arg(dest),
		)?;
	}

	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		fs::set_permissions(dest, fs::Permissions::from_mode(0o755))?;
	}
	Ok(())
}

/// 静的アーカイブ、別の OS 向けのバイナリ、アプリ内で解決できない読み込み名を断る。
fn check_binary(binary: &Path, name: &str, device: bool) -> Result<()> {
	let inspect = |option: &str| output(Command::new("xcrun").args(["otool", option]).arg(binary));
	let header = inspect("-hv")?;
	ensure!(
		header
			.split_whitespace()
			.any(|word| matches!(word, "DYLIB" | "MH_DYLIB")),
		"Expected a dynamic Mach-O library"
	);

	let expected = format!("@rpath/{name}.framework/{name}");
	let commands = inspect("-l")?;
	let mut command = "";
	let mut target = false;
	let mut identified = false;

	for line in commands.lines() {
		let mut fields = line.split_whitespace();
		let pair = (fields.next(), fields.next());
		match pair {
			(Some("cmd"), Some(value)) => {
				command = value;
				// 古い形式の iOS では、実機とシミュレーターの CPU が異なる。
				target |= device && value == "LC_VERSION_MIN_IPHONEOS";
			}
			(Some("platform"), Some(value)) if command == "LC_BUILD_VERSION" => {
				target |= if device {
					matches!(value.to_ascii_lowercase().as_str(), "2" | "ios")
				} else {
					matches!(
						value.to_ascii_lowercase().as_str(),
						"7" | "iossimulator" | "ios-simulator"
					)
				};
			}
			(Some("name"), Some(value)) if command == "LC_ID_DYLIB" => {
				identified = value == expected;
			}
			_ => {}
		}
	}
	ensure!(
		target,
		"Expected a framework built for {}",
		if device {
			"iOS devices"
		} else {
			"iOS Simulator"
		}
	);
	ensure!(identified, "Framework install name must be {expected}");
	Ok(())
}

/// ヘッダー、モジュール、元の署名情報を除く。Privacy Manifest とリソースの構造は保つ。
fn copy_resources(source: &Path, dest: &Path, executable: Option<&str>) -> Result<()> {
	for entry in fs::read_dir(source)? {
		let entry = entry?;
		let name = entry.file_name();
		let name = name.to_str().context("Invalid framework resource name")?;
		if Some(name) == executable
			|| matches!(
				name,
				"_CodeSignature"
					| "CodeResources"
					| "embedded.mobileprovision"
					| ".DS_Store"
					| "SC_Info"
			)
			|| (executable.is_some() && matches!(name, "Headers" | "PrivateHeaders" | "Modules"))
		{
			continue;
		}

		let src = entry.path();
		let dst = dest.join(name);
		let ty = entry.file_type()?;
		ensure!(
			!matches!(
				src.extension().and_then(|s| s.to_str()),
				Some("framework" | "dylib" | "appex" | "app" | "xpc")
			),
			"Nested code is not supported: {}",
			src.display()
		);
		if ty.is_dir() {
			fs::create_dir(&dst)?;
			copy_resources(&src, &dst, None)?;
		} else {
			ensure!(ty.is_file(), "Expected a regular file: {}", src.display());
			copy_file(&src, &dst)?;
		}
	}
	Ok(())
}

/// 上書きせず、読み取り専用の配布元からでも署名可能なコピーを作る。
fn copy_file(source: &Path, dest: &Path) -> Result<()> {
	let mut file = fs::File::create_new(dest)?;
	io::copy(&mut fs::File::open(source)?, &mut file)?;
	Ok(())
}

/// Xcode のツールの標準出力を取り出し、失敗した場合は理由を伝える。
fn output(command: &mut Command) -> Result<String> {
	let result = command
		.output()
		.context("Cannot inspect the iOS framework. Install Xcode")?;
	ensure!(
		result.status.success(),
		"Cannot process the iOS framework. {}",
		String::from_utf8_lossy(&result.stderr).trim()
	);
	Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}
