//! ストアに送る AAB の組み立てと署名を担当する。
//!
//! aapt2 で proto 形式にしたマニフェストとリソースを基本モジュールにまとめ、bundletool で
//! AAB にして jarsigner で署名する。bundletool は SDK に含まれないので、利用者が用意する。

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::apk::find_files;
use crate::{AndroidSdk, ApkInputs, LIBRARY_FILE, PackageError, PackagedApp, elf, tool};

/// 共有ライブラリを展開せず、16 KB に整列して読み込ませる指定。
const CONFIG: &str = r#"{"optimizations":{"uncompressNativeLibraries":{"enabled":true,"alignment":"PAGE_ALIGNMENT_16K"}}}"#;

/// アップロード鍵の指定。合言葉は引数にせず、環境変数で jarsigner に渡す。
#[derive(Debug, Clone, Copy)]
pub struct BundleSigning<'a> {
	pub keystore: &'a Path,
	pub alias: &'a str,
	pub store_password_env: &'a str,
	pub key_password_env: &'a str,
	/// 呼び出し元の環境変数にないキーストアの合言葉。`store_password_env` に入れる。
	pub password: Option<&'a str>,
}

impl AndroidSdk {
	/// 署名した AAB を `inputs.output` に作る。途中で失敗した場合、前のファイルは変わらない。
	pub fn bundle_app(
		&self,
		inputs: &ApkInputs,
		app: PackagedApp<'_>,
		bundletool: Option<&Path>,
		signing: BundleSigning<'_>,
	) -> Result<(), PackageError> {
		let parent = inputs
			.output
			.parent()
			.filter(|p| !p.as_os_str().is_empty())
			.unwrap_or(Path::new("."));
		let work = tempfile::Builder::new()
			.prefix(".ruvo-aab-")
			.tempdir_in(parent)
			.map_err(PackageError::io(parent))?;
		let module = work.path().join("base");
		let proto = work.path().join("proto.apk");
		let manifest = work.path().join("AndroidManifest.xml");

		fs::create_dir(&module).map_err(PackageError::io(&module))?;
		fs::write(&manifest, app.manifest).map_err(PackageError::io(&manifest))?;
		let compiled = app
			.res
			.map(|res| self.compile_resources(res, work.path()))
			.transpose()?;

		tool::run(
			"aapt2",
			Command::new(self.build_tool("aapt2"))
				.args(["link", "--proto-format", "--manifest"])
				.arg(&manifest)
				.arg("-I")
				.arg(self.android_jar())
				.arg("-o")
				.arg(&proto)
				.args(&compiled),
		)?;
		tool::run(
			"jar",
			Command::new(self.java_tool("jar"))
				.arg("xf")
				.arg(&proto)
				.current_dir(&module),
		)?;

		// 基本モジュールでは、マニフェスト、dex、素材の置き場所が決まっている。
		for folder in ["manifest", "dex", "assets"] {
			let path = module.join(folder);

			fs::create_dir(&path).map_err(PackageError::io(&path))?;
		}

		let linked = module.join("AndroidManifest.xml");

		fs::rename(&linked, module.join("manifest/AndroidManifest.xml"))
			.map_err(PackageError::io(&linked))?;
		fs::copy(app.dex, module.join("dex/classes.dex")).map_err(PackageError::io(app.dex))?;

		// アプリの Java と Kotlin は、追加の dex として同じ場所に置く。
		if let Some(code) = app.code {
			for file in find_files(code, "dex")? {
				let name = file.file_name().unwrap_or_default();

				fs::copy(&file, module.join("dex").join(name)).map_err(PackageError::io(&file))?;
			}
		}

		for (name, bytes) in [
			("application.js", app.script),
			("resources.json", app.resources),
		] {
			let path = module.join("assets").join(name);

			fs::write(&path, bytes).map_err(PackageError::io(&path))?;
		}

		for library in inputs.libraries {
			let bytes = fs::read(library.path).map_err(PackageError::io(library.path))?;

			elf::check(&bytes, library.abi).map_err(|reason| PackageError::Library {
				path: library.path.to_owned(),
				reason,
			})?;
			let folder = module.join("lib").join(library.abi.android_name());

			fs::create_dir_all(&folder).map_err(PackageError::io(&folder))?;
			fs::write(folder.join(LIBRARY_FILE), bytes).map_err(PackageError::io(&folder))?;
		}

		let zip = work.path().join("base.zip");
		let config = work.path().join("BundleConfig.json");
		let bundle = work.path().join("app.aab");

		tool::run(
			"jar",
			Command::new(self.java_tool("jar"))
				.args(["--create", "--no-manifest", "--file"])
				.arg(&zip)
				.arg("-C")
				.arg(&module)
				.arg("."),
		)?;
		fs::write(&config, CONFIG).map_err(PackageError::io(&config))?;
		let mut command = match bundletool {
			Some(jar) => {
				let mut command = Command::new(self.java_tool("java"));

				command.arg("-jar").arg(jar);
				command
			}
			None => Command::new("bundletool"),
		};

		command.arg("build-bundle");

		for (option, path) in [
			("--modules=", &zip),
			("--config=", &config),
			("--output=", &bundle),
		] {
			let mut argument = std::ffi::OsString::from(option);

			argument.push(path);
			command.arg(argument);
		}

		tool::run(
			"bundletool (set RUVO_BUNDLETOOL to the jar location)",
			&mut command,
		)?;
		let mut jarsigner = Command::new(self.java_tool("jarsigner"));

		if let Some(password) = signing.password {
			jarsigner.env(signing.store_password_env, password);
		}

		tool::run(
			"jarsigner",
			jarsigner
				.arg("-keystore")
				.arg(signing.keystore)
				.args(["-storepass:env", signing.store_password_env])
				.args(["-keypass:env", signing.key_password_env])
				.args(["-sigalg", "SHA256withRSA", "-digestalg", "SHA-256"])
				.arg(&bundle)
				.arg(signing.alias),
		)?;
		fs::rename(&bundle, inputs.output).map_err(PackageError::io(inputs.output))
	}
}
