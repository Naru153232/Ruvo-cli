//! キャッシュのキーと保存の単体テスト。

use super::*;

/// 最小のソースツリー。
fn source() -> tempfile::TempDir {
	let dir = tempfile::tempdir().unwrap();

	for (path, body) in [
		("Cargo.toml", "[workspace]"),
		("Cargo.lock", "lock"),
		("crates/ruvo-engine/src/main.rs", "fn main() {}"),
		("crates/ruvo-protocol/src/lib.rs", ""),
		("crates/ruvo-cli/src/main.rs", "fn main() {}"),
	] {
		write(dir.path(), path, body);
	}

	dir
}

/// 親ディレクトリごとファイルを書く。
fn write(root: &Path, path: &str, body: &str) {
	let path = root.join(path);

	fs::create_dir_all(path.parent().unwrap()).unwrap();
	fs::write(path, body).unwrap();
}

/// テスト用の rustc。
fn toolchain() -> Toolchain {
	Toolchain {
		version: "rustc 1".into(),
		target: "t".into(),
	}
}

/// テスト用のビルド対象。
fn build() -> Build {
	Build {
		optimize: None,
		features: Default::default(),
		platform: "headless",
		package: "ruvo-shell-headless",
		target: "t".into(),
		env: Vec::new(),
	}
}

/// Apple の最適化版も OS からの入口で panic を受け止められる。
#[test]
fn apple_packages_keep_unwinding() {
	for mode in [
		Optimization::Balanced,
		Optimization::Size,
		Optimization::Speed,
	] {
		for (platform, expected) in [("ios", "unwind"), ("macos", "unwind"), ("web", "abort")] {
			let mut target = Build {
				platform,
				..build()
			};

			target.configure(mode, Default::default());
			assert!(target.env.iter().any(|(name, value)| {
				name == "CARGO_PROFILE_RELEASE_PANIC" && value == expected
			}));
		}
	}
}

/// 位置情報を必要とする開発・調査用の Web ビルドと他のホストにはリンク設定を足さない。
#[test]
fn wasm_relocations_only_shrink_stripped_web_packages() {
	let mut web = Build {
		platform: "web",
		target: "wasm32-unknown-unknown".into(),
		..build()
	};

	assert_eq!(web.wasm_link_flag(), None);

	for mode in [Optimization::Debug, Optimization::Speed] {
		web.optimize = Some(mode);
		assert_eq!(web.wasm_link_flag(), None);
	}

	for mode in [Optimization::Balanced, Optimization::Size] {
		web.optimize = Some(mode);
		assert_eq!(
			web.wasm_link_flag(),
			Some("-Clink-arg=--compress-relocations")
		);
		let native = Build {
			optimize: Some(mode),
			..build()
		};

		assert_eq!(native.wasm_link_flag(), None);
	}
}

/// Apple の共通処理と描画、QuickJS、開発用の接続の変更は、それぞれを使うホストだけに反映する。
#[test]
fn host_keys_follow_target_and_development_dependencies() {
	let dir = source();
	let key = |platform, optimize| {
		let target = Build {
			platform,
			optimize,
			..build()
		};

		engine_key(dir.path(), &toolchain(), &target).unwrap()
	};
	let keys = || {
		[
			key("macos", None),
			key("ios", Some(Optimization::Size)),
			key("android", None),
			key("web", None),
			key("headless", None),
		]
	};

	for (name, expected) in [
		("ruvo-host-apple", [true, true, false, false, false]),
		("ruvo-render-apple", [true, true, false, false, false]),
		(
			"ruvo-notifications-apple",
			[true, false, false, false, false],
		),
		("ruvo-location-apple", [true, false, false, false, false]),
		("ruvo-media-apple", [true, false, false, false, false]),
		("ruvo-js-jsc", [true, true, false, false, false]),
		("ruvo-js-quickjs", [false, false, true, false, true]),
		("ruvo-render-cpu", [true, true, true, false, true]),
		("ruvo-dev-client", [true, false, true, false, true]),
	] {
		let before = keys();

		write(dir.path(), &format!("crates/{name}/src/lib.rs"), "changed");
		let after = keys();
		let actual = std::array::from_fn(|i| before[i] != after[i]);

		assert_eq!(expected, actual, "{name}");
	}
}

/// キーはエンジンの入力だけで変わる。
#[test]
fn key_changes_only_with_engine_inputs() {
	let dir = source();
	let key = || engine_key(dir.path(), &toolchain(), &build()).unwrap();
	let first = key();

	write(dir.path(), "crates/ruvo-cli/src/main.rs", "changed");
	write(dir.path(), "crates/ruvo-engine/target/junk", "x");
	write(dir.path(), "README.md", "x");
	write(dir.path(), "crates/ruvo-engine/tests/css.rs", "changed");
	write(dir.path(), "crates/ruvo-shell-web/web/main.js", "changed");
	write(dir.path(), "crates/ruvo-shell-ios/src/main.rs", "changed");
	write(
		dir.path(),
		"crates/ruvo-shell-headless/README.md",
		"changed",
	);
	write(dir.path(), "examples/counter/src/App.tsx", "changed");
	assert_eq!(key(), first);

	for path in [
		"Cargo.lock",
		"crates/ruvo-protocol/src/lib.rs",
		"crates/ruvo-render/src/lib.rs",
		"crates/ruvo-shell-headless/src/main.rs",
	] {
		let before = key();

		write(dir.path(), path, "changed");
		assert_ne!(key(), before, "{path}");
	}

	let keys = [
		Optimization::Balanced,
		Optimization::Speed,
		Optimization::Size,
	]
	.map(|mode| {
		let package = Build {
			optimize: Some(mode),
			..build()
		};

		engine_key(dir.path(), &toolchain(), &package).unwrap()
	});

	assert!(keys.iter().all(|candidate| *candidate != key()));
	assert_eq!(
		keys.iter().collect::<std::collections::BTreeSet<_>>().len(),
		3
	);

	let with_env = Build {
		env: vec![("SDK".into(), "18".into())],
		..build()
	};

	assert_ne!(
		engine_key(dir.path(), &toolchain(), &with_env).unwrap(),
		key()
	);

	let other = Toolchain {
		version: "rustc 2".into(),
		target: "t".into(),
	};

	assert_ne!(engine_key(dir.path(), &other, &build()).unwrap(), key());
	let macos = Build {
		package: "ruvo-shell-macos",
		..build()
	};

	assert_ne!(engine_key(dir.path(), &toolchain(), &macos).unwrap(), key());
}

/// 壊れたキャッシュは使わない。
#[test]
fn incomplete_cache_is_not_used() {
	let home = tempfile::tempdir().unwrap();
	let (h, b, t) = (home.path(), build(), toolchain());
	let built = h.join("built");

	fs::write(&built, "binary").unwrap();

	assert!(store(h, &b, "k", &h.join("missing"), &t).is_err());
	assert!(lookup(h, &b, "k").is_none());

	let cached = store(h, &b, "k", &built, &t).unwrap();

	assert_eq!(lookup(h, &b, "k"), Some(cached.clone()));

	fs::write(&cached, "bin").unwrap(); // 途中で切れた実行ファイル
	assert!(lookup(h, &b, "k").is_none());
	store(h, &b, "k", &built, &t).unwrap();
	assert!(lookup(h, &b, "k").is_some());
}

/// 壊れたキャッシュを修復する場合でも、同じ場所に追加された利用者のファイルを残す。
#[test]
fn repair_preserves_unknown_files() {
	let dir = tempfile::tempdir().unwrap();
	let root = dir.path();
	let built = root.join("app");

	fs::write(&built, "app").unwrap();
	let save = || store(root, &build(), "test", &built, &toolchain());
	let cached = save().unwrap();
	let note = cached.with_file_name("memo.txt");

	fs::write(&note, "残す").unwrap();
	fs::write(&cached, "bad").unwrap();
	assert!(save().is_err());
	assert_eq!(fs::read_to_string(note).unwrap(), "残す");
	assert_eq!(fs::read_to_string(cached).unwrap(), "bad");
}

/// ディレクトリの成果物も保存できる。
#[test]
fn directory_artifacts_are_cached() {
	let home = tempfile::tempdir().unwrap();
	let app = home.path().join("Ruvo.app");

	write(&app, "Contents/MacOS/ruvo", "binary");
	let cached = store(home.path(), &build(), "k", &app, &toolchain()).unwrap();

	assert!(cached.join("Contents/MacOS/ruvo").is_file());
	assert_eq!(lookup(home.path(), &build(), "k"), Some(cached));
}

/// ファイル長を保った破損、ディレクトリ外の参照、ファイルの差し替えを検出する。
#[test]
fn rejects_corruption_even_at_the_same_size() {
	let home = tempfile::tempdir().unwrap();
	let (h, b, t) = (home.path(), build(), toolchain());
	let built = h.join("app");

	write(h, "app/index.html", "first");
	let cached = store(h, &b, "k", &built, &t).unwrap();

	fs::write(cached.join("index.html"), "other").unwrap();
	assert!(lookup(h, &b, "k").is_none());

	for name in ["/app", "..", ".", "a/b", "x/../app", "app/"] {
		assert_eq!(integrity::child(h, name), None);
	}
}

/// 外部参照を含む成果物はそもそもキャッシュに登録しない。
#[cfg(unix)]
#[test]
fn ignores_artifact_links() {
	let home = tempfile::tempdir().unwrap();
	let h = home.path();

	write(h, "other", "data");
	std::os::unix::fs::symlink(h.join("other"), h.join("link")).unwrap();
	assert!(store(h, &build(), "k", &h.join("link"), &toolchain()).is_err());
}

/// 一覧検査は壊れたファイルを報告し、勝手に消さない。
#[test]
fn inventory_detects_damage_without_deleting() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("sample");

	write(dir.path(), "sample", "ok");
	let key = "ab".repeat(16);
	let artifact = store(dir.path(), &build(), &key, &path, &toolchain()).unwrap();

	assert!(list(dir.path(), None, true, false).is_ok());
	fs::write(&artifact, "NG").unwrap();
	assert!(list(dir.path(), None, true, false).is_err());
	assert_eq!(fs::read_to_string(artifact).unwrap(), "NG");
}

/// 位置取得の明示的な指定は、対応する Android、macOS、iOS の配布ホストだけを切り替える。
#[test]
fn location_changes_only_the_supported_caches() {
	let source = source();

	for platform in ["android", "macos", "ios", "web", "headless"] {
		let supported = matches!(platform, "android" | "macos" | "ios");
		let key = |location| {
			let mut b = Build {
				platform,
				..build()
			};

			b.configure(
				Optimization::Size,
				ruvo_compiler::NativeFeatures {
					location,
					..Default::default()
				},
			);
			assert_eq!(
				b.cargo_features().contains("location"),
				supported && location
			);
			engine_key(source.path(), &toolchain(), &b).unwrap()
		};

		assert_eq!(key(true) != key(false), supported);
	}
}

/// 実際に対象 OS で使える機能だけが Cargo の引数とキーを変える。
#[test]
fn packaged_features_match_the_platform_and_cache() {
	let source = source();
	let target = |platform, storage, haptics| {
		let mut b = Build {
			platform,
			..build()
		};

		b.configure(
			Optimization::Size,
			ruvo_compiler::NativeFeatures {
				storage,
				haptics,
				..Default::default()
			},
		);
		b
	};
	let key = |b: &Build| engine_key(source.path(), &toolchain(), b).unwrap();
	let camera = |platform| {
		let mut build = Build {
			platform,
			..build()
		};

		build.configure(
			Optimization::Size,
			ruvo_compiler::NativeFeatures {
				camera: true,
				..Default::default()
			},
		);
		build
	};
	let android = camera("android");

	assert_eq!(android.cargo_features(), "packaged,camera");
	assert_ne!(key(&android), key(&target("android", false, false)));
	let ios = camera("ios");

	assert_eq!(ios.cargo_features(), "packaged,camera");
	assert_ne!(key(&ios), key(&target("ios", false, false)));

	let macos = camera("macos");

	assert_eq!(macos.cargo_features(), "packaged,camera");
	assert_ne!(key(&macos), key(&target("macos", false, false)));

	for platform in ["web", "headless"] {
		assert_eq!(camera(platform).cargo_features(), "packaged");
		assert_eq!(key(&camera(platform)), key(&target(platform, false, false)));
	}

	let ios = target("ios", true, true);

	assert_eq!(ios.cargo_features(), "packaged,storage,haptics");
	let both = key(&ios);
	let storage = key(&target("ios", true, false));
	let haptics = key(&target("ios", false, true));
	let neither = key(&target("ios", false, false));
	let mut files = target("ios", false, false);

	files.features.files = true;
	assert_eq!(files.cargo_features(), "packaged,files");
	let file_key = key(&files);
	let mut notices = target("ios", false, false);

	notices.features.notifications = true;
	assert_eq!(notices.cargo_features(), "packaged,notifications");
	let notice_key = key(&notices);
	let versions = [&both, &storage, &haptics, &neither, &file_key, &notice_key];

	assert_eq!(
		versions
			.into_iter()
			.collect::<std::collections::HashSet<_>>()
			.len(),
		versions.len()
	);
	assert_ne!(
		key(&target("macos", true, false)),
		key(&target("macos", true, true))
	);
	assert_eq!(
		key(&target("web", false, false)),
		key(&target("web", true, true))
	);
	write(
		source.path(),
		"crates/ruvo-notifications-apple/src/lib.rs",
		"changed",
	);
	assert_ne!(key(&notices), notice_key);
	assert_eq!(key(&ios), both);
	write(source.path(), "crates/ruvo-storage/src/lib.rs", "changed");
	assert_ne!(key(&ios), both);
	assert_ne!(key(&files), file_key);
	assert_eq!(key(&target("ios", false, true)), haptics);
	let app = source.path().join("demo");

	fs::write(&app, "demo").unwrap();
	store(source.path(), &ios, &both, &app, &toolchain()).unwrap();
	assert!(lookup(source.path(), &ios, &both).is_some());
	assert!(lookup(source.path(), &target("ios", true, false), &both).is_none());
}

/// 画像の展開は Linux だけが同梱し、SVG は自分で描けない OS だけが同梱する。
#[test]
fn asset_formats_select_native_decoders() {
	let features = |platform| {
		let mut b = Build {
			platform,
			..build()
		};

		b.configure(
			Optimization::Balanced,
			ruvo_compiler::NativeFeatures {
				svg: true,
				png: true,
				..Default::default()
			},
		);
		b.cargo_features()
	};

	assert_eq!(features("linux"), "packaged,svg,png");
	assert_eq!(features("ios"), "packaged,svg");
	assert_eq!(features("web"), "packaged");
}

/// C のコードのパスも置き換える。空白を含むパスと MSVC では、ビルドを壊さないように指定しない。
#[test]
fn c_sources_hide_the_build_location() {
	let prefixes = [
		(PathBuf::from("/home/a/.cache/ruvo/build"), "/ruvo-target"),
		(PathBuf::from("/home/a b/.cargo"), "/cargo"),
	];
	// 利用者が使っていない名前の対象で確かめる。
	let (name, value) = super::key::c_remaps("test-unknown-none", &prefixes).unwrap();

	assert_eq!(name, "CFLAGS_test_unknown_none");
	assert_eq!(
		value,
		"-ffile-prefix-map=/home/a/.cache/ruvo/build=/ruvo-target"
	);
	assert!(super::key::c_remaps("x86_64-pc-windows-msvc", &prefixes).is_none());
}
