//! Android ホストの共通部分と、アプリ別に選択したサービスの組み込みを検証する。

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

/// PDF を選んだときだけ、通信と描画の待ち行列も一緒に組み込む。
#[test]
fn includes_jobs_only_for_pdf() {
	for (pdf, web_view) in [(false, false), (true, false), (false, true), (true, true)] {
		let features = AppFeatures {
			pdf,
			web_view,
			..AppFeatures::default()
		};
		let mut files = Vec::new();

		service_factories(Path::new("shell/java"), features, &mut files);

		for name in ["PdfPages.java", "PdfJobs.java"] {
			let count = files.iter().filter(|path| path.ends_with(name)).count();

			assert_eq!(count, usize::from(pdf));
		}
	}
}

/// OS を起動せず、一時ディレクトリに Java クラスと dex だけを生成する。
fn compile_host(sdk: &AndroidSdk, entry: &str, mode: &str, features: AppFeatures) {
	let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ruvo-shell-android");
	let work = tempfile::tempdir().unwrap();
	let output = work.path().join("output");

	fs::create_dir(&output).unwrap();
	sdk.compile_java(
		&shell.join("java"),
		&shell.join(entry),
		mode,
		features,
		work.path(),
		&output,
	)
	.unwrap();
	assert!(output.join("classes.dex").is_file());

	let classes = work.path().join("classes/dev/ruvo/shell");
	let has = |name: &str| classes.join(format!("{name}.class")).is_file();

	for name in [
		"RuvoView",
		"RuvoView$Service",
		"ViewFrames",
		"ViewInput",
		"ViewServices",
		"ViewDevice",
	] {
		assert!(has(name), "{entry}: {name}");
	}

	assert_eq!(has("IconReceiver"), entry == "packaged");
	assert_eq!(has("PdfPages"), features.pdf);
	assert_eq!(has("PdfJobs"), features.pdf);
	assert_eq!(has("WebPages"), features.web_view);
	assert_eq!(has("VideoOverlays"), features.video);
	assert_eq!(has("CameraCapture"), features.camera);
	assert_eq!(has("WidgetUpdater"), features.widgets);
	assert_eq!(has("ApproximateLocation"), features.location);
	assert_eq!(has("PendingActivity"), features.share || features.picker);
}

/// Java の実際の依存関係を、選択だけ・共有だけ・両方の配布構成で調べる。
#[test]
#[ignore = "Android SDK、NDK と JDK が必要"]
fn compiles_activity_services() {
	let sdk = AndroidSdk::find().unwrap();

	for (share, picker) in [(true, false), (false, true), (true, true)] {
		let features = AppFeatures {
			share,
			picker,
			..AppFeatures::default()
		};

		compile_host(&sdk, "packaged", "--release", features);
	}
}

/// 最小構成、すべての窓口を持つ配布版、共有の開発用ホストで共通の画面を組み込める。
#[test]
#[ignore = "Android SDK、NDK と JDK が必要"]
fn compiles_view_for_development_and_packaged_apps() {
	let sdk = AndroidSdk::find().unwrap();
	let all = AppFeatures {
		widgets: true,
		..DEVELOPMENT_FEATURES
	};

	compile_host(&sdk, "packaged", "--release", AppFeatures::default());
	compile_host(&sdk, "packaged", "--release", all);
	compile_host(&sdk, "development", "--debug", DEVELOPMENT_FEATURES);
}

/// PDF 単独と Web ページを併用する場合の両方で、必要なファイルを確かめる。
#[test]
#[ignore = "Android SDK、NDK と JDK が必要"]
fn compiles_pdf() {
	let sdk = AndroidSdk::find().unwrap();

	for web_view in [false, true] {
		let features = AppFeatures {
			pdf: true,
			web_view,
			..AppFeatures::default()
		};

		compile_host(&sdk, "packaged", "--release", features);
	}
}
