//! APK の組み立てを担当する。
//!
//! 主な機能
//! - Java のコンパイルと dex への変換
//! - マニフェスト、dex、共有ライブラリのまとめ
//! - 16 KB の整列と、開発用の署名

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Abi, AndroidSdk, MIN_SDK, PackageError, elf, keystore, tool};

/// ネイティブライブラリの選択に合わせて Java 側の OS 呼び出しも切り替える。
#[derive(Debug, Default, Clone, Copy)]
pub struct AppFeatures {
	pub storage: bool,
	pub haptics: bool,
	pub notifications: bool,
	pub camera: bool,
	pub location: bool,
	pub widgets: bool,
	pub network: bool,
	pub secrets: bool,
	pub biometrics: bool,
	pub share: bool,
	pub picker: bool,
	pub clipboard: bool,
	/// 音声の再生。
	pub audio: bool,
	/// 動画の再生と、描画面の上の表示。
	pub video: bool,
	/// アプリのソースに書かれた Java と Kotlin の呼び出し。
	pub native: bool,
	/// `ruvo/photos` の写真の選択と保存。
	pub photos: bool,
	/// センサーと端末の状態 (ruvo/motion と ruvo/system)。
	pub device: bool,
	/// バックグラウンドの予約 (ruvo/background-tasks)。
	pub background: bool,
	/// 連絡先 (ruvo/contacts)。
	pub contacts: bool,
	/// カレンダーの予定 (ruvo/calendar)。
	pub calendar: bool,
	/// Web のページの表示 (ruvo/web-view)。
	pub web_view: bool,
	/// PDF の表示 (ruvo/pdf-view)。
	pub pdf: bool,
}

/// 通信などの窓口を作る Java のメソッドを返し、選んだ実装だけを javac に渡す。
fn service_factories(sources: &Path, features: AppFeatures, files: &mut Vec<PathBuf>) -> String {
	let services = sources.with_file_name("services");
	let pages = sources.with_file_name("pages");

	if features.web_view || features.pdf {
		files.push(pages.join("PageOverlays.java"));
	}

	if features.share || features.picker {
		files.push(services.join("PendingActivity.java"));
	}

	[
		(
			"network",
			features.network,
			"NetworkRequests",
			"view, handler",
		),
		(
			"secrets",
			features.secrets,
			"SecretStore",
			"view, activity, handler",
		),
		(
			"biometrics",
			features.biometrics,
			"BiometricCheck",
			"view, activity, handler",
		),
		(
			"share",
			features.share,
			"ShareSheet",
			"view, activity, handler",
		),
		(
			"picker",
			features.picker,
			"FileChooser",
			"view, activity, handler",
		),
		(
			"clipboardData",
			features.clipboard,
			"ClipboardData",
			"view, activity, handler",
		),
		(
			"appNative",
			features.native,
			"AppNative",
			"view, activity, handler",
		),
		(
			"photos",
			features.photos,
			"Photos",
			"view, activity, handler",
		),
		(
			"device",
			features.device,
			"DeviceEvents",
			"view, activity, handler",
		),
		(
			"background",
			features.background,
			"BackgroundJobs.Screen",
			"view, activity, handler",
		),
		(
			"contacts",
			features.contacts,
			"Contacts",
			"view, activity, handler",
		),
		(
			"calendar",
			features.calendar,
			"CalendarEvents",
			"view, activity, handler",
		),
		(
			"webView",
			features.web_view,
			"WebPages",
			"view, activity, handler",
		),
		("pdf", features.pdf, "PdfPages", "view, activity, handler"),
	]
	.into_iter()
	.map(|(name, used, class, arguments)| {
		let value = if used {
			// 内側のクラスは、外側のクラスのファイルにある。
			let file = class.split('.').next().unwrap_or(class);
			let folder = if matches!(name, "webView" | "pdf") {
				&pages
			} else {
				&services
			};

			files.push(folder.join(format!("{file}.java")));

			if class == "ClipboardData" {
				files.push(folder.join("ClipImageProvider.java"));
			}

			format!("new {class}({arguments})")
		} else {
			"null".to_owned()
		};

		format!(
			"\t/** 使うアプリだけが {name} の窓口を作る。 */\n\
			 \tstatic RuvoView.Service {name}(RuvoView view, android.app.Activity activity,\n\
			 \t\t\tandroid.os.Handler handler) {{ return {value}; }}\n"
		)
	})
	.collect()
}

/// 連絡先とカレンダーの窓口が共有する土台。どちらかを使うときに一度だけ javac に渡す。
fn permission_service(sources: &Path, features: AppFeatures, files: &mut Vec<PathBuf>) {
	if features.contacts || features.calendar {
		files.push(
			sources
				.with_file_name("services")
				.join("PermissionService.java"),
		);
	}
}

/// APK に入れる共有ライブラリ。
#[derive(Debug, Clone, Copy)]
pub struct NativeLibrary<'a> {
	pub abi: Abi,
	pub path: &'a Path,
}

/// APK の材料と出力先。
#[derive(Debug, Clone, Copy)]
pub struct ApkInputs<'a> {
	/// `AndroidManifest.xml` と `java/` のある場所。普段は `crates/ruvo-shell-android`。
	pub shell: &'a Path,
	/// CPU の種類ごとに1つ。
	pub libraries: &'a [NativeLibrary<'a>],
	/// 作る APK の場所。途中で失敗した場合、前のファイルは変わらない。
	pub output: &'a Path,
}

/// ローカルで起動する APK に含めるアプリ固有のファイル。
#[derive(Debug, Clone, Copy)]
pub struct PackagedApp<'a> {
	pub script: &'a [u8],
	pub resources: &'a [u8],
	pub manifest: &'a str,
	pub dex: &'a Path,
	/// アイコンなどのリソースのフォルダ。指定がなければリソースを入れない。
	pub res: Option<&'a Path>,
	/// [`AndroidSdk::compile_code`] が作った dex のフォルダー。
	pub code: Option<&'a Path>,
}

impl AndroidSdk {
	/// APK を作って署名する。
	pub fn package(&self, inputs: &ApkInputs) -> Result<(), PackageError> {
		self.build_apk(inputs, None)
	}

	/// アプリのソースや表示名に依存しない起動コードとネイティブライブラリを準備する。
	pub fn prepare_app_host(
		&self,
		shell: &Path,
		release: &Path,
		features: AppFeatures,
	) -> Result<PathBuf, PackageError> {
		let work = tempfile::tempdir_in(release).map_err(PackageError::io(release))?;
		let contents = work.path().join("host");

		fs::create_dir(&contents).map_err(PackageError::io(&contents))?;
		self.compile_java(
			&shell.join("java"),
			&shell.join("packaged/AppSource.java"),
			"--release",
			features,
			work.path(),
			&contents,
		)?;
		let dex = contents.join("classes.dex");

		if !dex.is_file() || contents.join("classes2.dex").exists() {
			return Err(PackageError::missing(
				"a single classes.dex",
				"Check the host Java sources.",
			));
		}

		let library = release.join(crate::LIBRARY_FILE);

		fs::copy(&library, contents.join(crate::LIBRARY_FILE))
			.map_err(PackageError::io(&library))?;
		let host = release.join("ruvo-android");

		if host.try_exists().map_err(PackageError::io(&host))? {
			fs::remove_dir_all(&host).map_err(PackageError::io(&host))?;
		}

		fs::rename(&contents, &host).map_err(PackageError::io(&host))?;
		Ok(host)
	}

	/// 接続先や通信権限を持たず、組み込みファイルで起動するローカル確認用 APK を作る。
	pub fn package_app(
		&self,
		inputs: &ApkInputs,
		app: PackagedApp<'_>,
	) -> Result<(), PackageError> {
		self.build_apk(inputs, Some(app))
	}

	/// ライブラリのページ境界を確認した後、一時領域で組み立てて出力先に移す。
	fn build_apk(
		&self,
		inputs: &ApkInputs,
		files: Option<PackagedApp<'_>>,
	) -> Result<(), PackageError> {
		for library in inputs.libraries {
			let bytes = fs::read(library.path).map_err(PackageError::io(library.path))?;

			elf::check(&bytes, library.abi).map_err(|reason| PackageError::Library {
				path: library.path.to_owned(),
				reason,
			})?;
		}

		// 完成後に rename で移せるよう、出力先と同じ場所で作業する。
		let parent = inputs
			.output
			.parent()
			.filter(|p| !p.as_os_str().is_empty())
			.unwrap_or(Path::new("."));
		let work = tempfile::Builder::new()
			.prefix(".ruvo-apk-")
			.tempdir_in(parent)
			.map_err(PackageError::io(parent))?;
		let apk = self.assemble(inputs, work.path(), files)?;

		fs::rename(apk, inputs.output).map_err(PackageError::io(inputs.output))
	}

	/// 開発用と同梱用で、起動処理とマニフェストを明示的に分ける。
	fn assemble(
		&self,
		inputs: &ApkInputs,
		work: &Path,
		files: Option<PackagedApp<'_>>,
	) -> Result<PathBuf, PackageError> {
		let contents = work.join("contents");

		fs::create_dir(&contents).map_err(PackageError::io(&contents))?;
		let mut compiled = None;
		let manifest = if let Some(PackagedApp {
			script,
			resources,
			manifest,
			dex,
			res,
			code,
		}) = files
		{
			if let Some(res) = res {
				compiled = Some(self.compile_resources(res, work)?);
			}

			let dir = contents.join("assets");

			fs::create_dir(&dir).map_err(PackageError::io(&dir))?;

			for (name, bytes) in [("application.js", script), ("resources.json", resources)] {
				let path = dir.join(name);

				fs::write(&path, bytes).map_err(PackageError::io(&path))?;
			}

			let path = work.join("AndroidManifest.xml");

			fs::write(&path, manifest).map_err(PackageError::io(&path))?;
			fs::copy(dex, contents.join("classes.dex")).map_err(PackageError::io(dex))?;

			if let Some(code) = code {
				for file in find_files(code, "dex")? {
					let name = file.file_name().unwrap_or_default();

					fs::copy(&file, contents.join(name)).map_err(PackageError::io(&file))?;
				}
			}

			path
		} else {
			self.compile_java(
				&inputs.shell.join("java"),
				&inputs.shell.join("development/AppSource.java"),
				"--debug",
				AppFeatures {
					storage: true,
					haptics: true,
					notifications: true,
					camera: true,
					// 共用の開発用 APK なので、起動のたびに CLI が位置の許可を取り消す。
					location: true,
					// ウィジェットの種類はアプリごとのマニフェストで決まる。
					widgets: false,
					network: true,
					secrets: true,
					biometrics: true,
					share: true,
					picker: true,
					clipboard: true,
					audio: true,
					video: true,
					native: true,
					photos: true,
					device: true,
					background: true,
					contacts: true,
					calendar: true,
					web_view: true,
					pdf: true,
				},
				work,
				&contents,
			)?;
			inputs.shell.join("AndroidManifest.xml")
		};

		for library in inputs.libraries {
			let folder = contents.join("lib").join(library.abi.android_name());

			fs::create_dir_all(&folder).map_err(PackageError::io(&folder))?;
			let target = folder.join(crate::LIBRARY_FILE);

			fs::copy(library.path, &target).map_err(PackageError::io(library.path))?;
		}

		let unaligned = work.join("unaligned.apk");

		tool::run(
			"aapt2",
			Command::new(self.build_tool("aapt2"))
				.args(["link", "--manifest"])
				.arg(&manifest)
				.arg("-I")
				.arg(self.android_jar())
				.arg("-o")
				.arg(&unaligned)
				.args(&compiled),
		)?;
		self.add_files(&unaligned, &contents)?;
		self.finish(&unaligned, work)
	}

	/// フォルダーの中身を APK に加える。
	pub(crate) fn add_files(&self, apk: &Path, contents: &Path) -> Result<(), PackageError> {
		// 共有ライブラリは展開せずに APK から直接読み込むので、圧縮しない（0）。
		tool::run(
			"jar",
			Command::new(self.java_tool("jar"))
				.arg("uf0M")
				.arg(apk)
				.arg("-C")
				.arg(contents)
				.arg("."),
		)
	}

	/// 整列と署名をして、完成した APK の場所を返す。
	pub(crate) fn finish(&self, unaligned: &Path, work: &Path) -> Result<PathBuf, PackageError> {
		let apk = work.join("aligned.apk");
		let zipalign = self.build_tool("zipalign");

		tool::run(
			"zipalign",
			Command::new(&zipalign)
				.args(["-f", "-P", "16", "4"])
				.args([unaligned, &apk]),
		)?;
		self.sign(&apk)?;
		tool::run(
			"zipalign -c",
			Command::new(&zipalign)
				.args(["-c", "-P", "16", "4"])
				.arg(&apk),
		)?;
		Ok(apk)
	}

	/// リソースを aapt2 の中間形式にまとめる。
	pub(crate) fn compile_resources(
		&self,
		res: &Path,
		work: &Path,
	) -> Result<PathBuf, PackageError> {
		let output = work.join("resources.zip");

		tool::run(
			"aapt2",
			Command::new(self.build_tool("aapt2"))
				.args(["compile", "--dir"])
				.arg(res)
				.arg("-o")
				.arg(&output),
		)?;
		Ok(output)
	}

	/// Java のソースを `classes.dex` に変換し、`contents` に置く。
	///
	/// `mode` は D8 の指定。`--release` は局所変数の名前などを除き、例外の行番号は残す。
	fn compile_java(
		&self,
		sources: &Path,
		entry: &Path,
		mode: &str,
		features: AppFeatures,
		work: &Path,
		contents: &Path,
	) -> Result<(), PackageError> {
		// 選択した機能だけが実装クラスを参照し、同じ条件で javac にソースを渡す。
		let mut files = find_files(sources, "java")?;
		let notifications = if features.notifications {
			files.extend(find_files(
				&sources.with_file_name("notifications"),
				"java",
			)?);
			"new LocalNotifications(view, activity, handler)"
		} else {
			"null"
		};
		let camera = if features.camera {
			files.push(sources.with_file_name("camera").join("CameraCapture.java"));
			"new CameraCapture(view, activity, handler)"
		} else {
			"null"
		};
		let location = if features.location {
			files.push(
				sources
					.with_file_name("location")
					.join("ApproximateLocation.java"),
			);
			"new ApproximateLocation(view, activity, handler)"
		} else {
			"null"
		};
		let widgets = if features.widgets {
			files.extend(find_files(&sources.with_file_name("widgets"), "java")?);
			"new WidgetUpdater(activity)"
		} else {
			"null"
		};
		let services = service_factories(sources, features, &mut files);

		permission_service(sources, features, &mut files);
		let media = if features.audio || features.video {
			files.push(sources.with_file_name("media").join("MediaPlayback.java"));
			"new MediaPlayback(view, activity, handler)"
		} else {
			"null"
		};
		let overlays = if features.video {
			files.push(sources.with_file_name("media").join("VideoOverlays.java"));
			"new VideoOverlays(view, activity, media)"
		} else {
			"null"
		};
		let flags = work.join("DeviceFeatures.java");
		let definitions = format!(
			"// このホストに組み込む機能。\npackage dev.ruvo.shell;\nfinal class DeviceFeatures {{\n\
			 \tstatic final boolean STORAGE = {};\n\tstatic final boolean HAPTICS = {};\n\
			 \t/** 通知を選んだアプリのみ利用できる。 */\n\
			 \tstatic RuvoView.Notifications notifications(RuvoView view, android.app.Activity activity,\n\
			 \t\t\tandroid.os.Handler handler) {{ return {notifications}; }}\n\
			 \t/** 撮影を選んだアプリのみ標準カメラへの窓口を作る。 */\n\
			 \tstatic RuvoView.Camera camera(RuvoView view, android.app.Activity activity,\n\
			 \t\t\tandroid.os.Handler handler) {{ return {camera}; }}\n\
			 \t/** 概算の位置を選択したアプリのみ測位の窓口を作る。 */\n\
			 \tstatic RuvoView.Positioning location(RuvoView view, android.app.Activity activity,\n\
			 \t\t\tandroid.os.Handler handler) {{ return {location}; }}\n\
			 \t/** ウィジェットを設定したアプリのみ表示を更新する。 */\n\
			 \tstatic RuvoView.Widgets widgets(android.app.Activity activity) {{ return {widgets}; }}\n\
			 \t/** 音声を再生するアプリのみ再生の窓口を作る。 */\n\
			 \tstatic RuvoView.Media media(RuvoView view, android.app.Activity activity,\n\
			 \t\t\tandroid.os.Handler handler) {{ return {media}; }}\n\
			 \t/** 動画を使うアプリのみ、描画面の上に再生の表示を重ねる。 */\n\
			 \tstatic RuvoView.Overlays overlays(RuvoView view, android.app.Activity activity,\n\
			 \t\t\tRuvoView.Media media) {{ return {overlays}; }}\n{services}}}\n",
			features.storage, features.haptics
		);

		fs::write(&flags, definitions).map_err(PackageError::io(&flags))?;
		let classes = work.join("classes.jar");
		let folder = work.join("classes");

		fs::create_dir_all(&folder).map_err(PackageError::io(&folder))?;
		tool::run(
			"javac",
			Command::new(self.java_tool("javac"))
				.args(["-encoding", "UTF-8", "--release", "11", "-Xlint:-options"])
				.arg("-classpath")
				.arg(self.android_jar())
				.arg("-d")
				.arg(&folder)
				.arg(entry)
				.arg(&flags)
				.args(files),
		)?;
		tool::run(
			"jar",
			Command::new(self.java_tool("jar"))
				.arg("cf0M")
				.arg(&classes)
				.arg("-C")
				.arg(&folder)
				.arg("."),
		)?;
		tool::run(
			"d8",
			Command::new(self.java_tool("java"))
				.arg("-cp")
				.arg(self.build_jar("d8.jar"))
				.args(["com.android.tools.r8.D8", mode, "--min-api"])
				.arg(MIN_SDK.to_string())
				.arg("--lib")
				.arg(self.android_jar())
				.arg("--output")
				.arg(contents)
				.arg(&classes),
		)
	}

	/// 開発用の鍵で署名する。整列は崩れない。
	fn sign(&self, apk: &Path) -> Result<(), PackageError> {
		let keystore = keystore::ensure(&self.java_tool("keytool"))?;
		let password = format!("pass:{}", keystore::PASSWORD);

		tool::run(
			"apksigner",
			Command::new(self.java_tool("java"))
				.arg("-jar")
				.arg(self.build_jar("apksigner.jar"))
				.arg("sign")
				.arg("--ks")
				.arg(&keystore)
				.args(["--ks-key-alias", keystore::ALIAS])
				.args(["--ks-pass", &password, "--key-pass", &password])
				// 整列を保つ。既定では 4 KB に詰め直すことがある。
				.args(["--alignment-preserved", "true"])
				.args(["--v4-signing-enabled", "false"])
				.arg(apk),
		)
	}
}

/// 拡張子が一致するファイルを、フォルダーの中から名前の順に集める。
pub(crate) fn find_files(folder: &Path, extension: &str) -> Result<Vec<PathBuf>, PackageError> {
	let mut found = Vec::new();
	let mut pending = vec![folder.to_owned()];

	while let Some(folder) = pending.pop() {
		for entry in fs::read_dir(&folder).map_err(PackageError::io(&folder))? {
			let path = entry.map_err(PackageError::io(&folder))?.path();

			if path.is_dir() {
				pending.push(path);
			} else if path.extension().is_some_and(|e| e == extension) {
				found.push(path);
			}
		}
	}

	found.sort();
	Ok(found)
}

#[cfg(test)]
mod service_tests {
	use super::*;

	/// 共有とファイル選択を同時に使っても、共通の Java ファイルは一つだけ渡す。
	#[test]
	fn includes_pending_activity_only_when_used() {
		for (share, picker) in [(false, false), (true, false), (false, true), (true, true)] {
			let features = AppFeatures {
				share,
				picker,
				..AppFeatures::default()
			};
			let mut files = Vec::new();

			service_factories(Path::new("shell/java"), features, &mut files);
			let count = files
				.iter()
				.filter(|path| path.ends_with("PendingActivity.java"))
				.count();

			assert_eq!(count, usize::from(share || picker));
		}
	}

	/// Java の実際の依存関係を、選択だけ・共有だけ・両方の配布構成で調べる。
	#[test]
	#[ignore = "Android SDK、NDK と JDK が必要"]
	fn compiles_activity_services() {
		let sdk = AndroidSdk::find().unwrap();
		let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ruvo-shell-android");

		for (share, picker) in [(false, false), (true, false), (false, true), (true, true)] {
			let work = tempfile::tempdir().unwrap();
			let output = work.path().join("output");
			let features = AppFeatures {
				share,
				picker,
				..AppFeatures::default()
			};

			fs::create_dir(&output).unwrap();
			sdk.compile_java(
				&shell.join("java"),
				&shell.join("packaged/AppSource.java"),
				"--release",
				features,
				work.path(),
				&output,
			)
			.unwrap();
			assert!(output.join("classes.dex").is_file());
		}
	}
}
