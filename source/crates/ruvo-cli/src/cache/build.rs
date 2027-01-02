//! ビルド対象ごとの最適化設定と配布時の Cargo features。

use ruvo_compiler::{NativeFeatures, NativeModules};

/// 配布用 Rust バイナリの最適化。標準は `Balanced`。
/// `debug` は原因を調べるための配布版で、記号と行の情報を残す。
#[derive(Debug, Clone, Copy, clap::ValueEnum, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Optimization {
	Debug,
	Balanced,
	Size,
	Speed,
}

impl Optimization {
	/// 生成物とキャッシュの区別に使う安定した名前。
	pub(crate) fn name(self) -> &'static str {
		match self {
			Self::Debug => "debug",
			Self::Balanced => "balanced",
			Self::Size => "size",
			Self::Speed => "speed",
		}
	}
}

/// 何を作るか。プラットフォームごとに異なる。
#[derive(Debug, Clone)]
pub struct Build {
	/// None のときだけ、開発接続を含める。
	pub optimize: Option<Optimization>,
	/// 配布時にこのホストへ組み込む機能。
	pub features: NativeFeatures,
	/// キャッシュを分ける名前。
	pub platform: &'static str,
	pub package: &'static str,
	pub target: String,
	/// cargo に渡す環境変数。キーにも含めるので、結果を変える値はここに置く。
	pub env: Vec<(String, std::ffi::OsString)>,
}

/// OS 固有の機能のうち、その OS のホストが受け持つもの。
fn native(platform: &str, requested: NativeModules) -> NativeModules {
	let desktop = NativeModules {
		app: requested.app,
		background: requested.background,
		photos: requested.photos,
		..Default::default()
	};

	match platform {
		"ios" => NativeModules {
			mac: false,
			..requested
		},
		"macos" => NativeModules {
			mac: requested.mac,
			system: requested.system,
			symbol: requested.symbol,
			web_view: requested.web_view,
			map: requested.map,
			pdf: requested.pdf,
			..desktop
		},
		"linux" | "windows" => desktop,
		"android" => NativeModules {
			app: requested.app,
			photos: requested.photos,
			motion: requested.motion,
			system: requested.system,
			background: requested.background,
			contacts: requested.contacts,
			calendar: requested.calendar,
			web_view: requested.web_view,
			pdf: requested.pdf,
			..Default::default()
		},
		_ => Default::default(),
	}
}

impl Build {
	/// 開発用は待ち時間を優先する。描画と QuickJS だけは Cargo.toml の設定で速さを保つ。
	pub fn configure_development(&mut self) {
		self.env
			.push(("CARGO_PROFILE_RELEASE_OPT_LEVEL".into(), "1".into()));
	}

	/// 配布用だけがアプリから必要な機能を選ぶ。開発時は次の編集で増減しうる。
	pub(super) fn configure(&mut self, mode: Optimization, requested: NativeFeatures) {
		self.optimize = Some(mode);
		self.features = NativeFeatures {
			storage: requested.storage
				&& matches!(
					self.platform,
					"ios" | "android" | "macos" | "linux" | "windows"
				),
			files: requested.files
				&& matches!(
					self.platform,
					"ios" | "android" | "macos" | "linux" | "windows"
				),
			haptics: requested.haptics && matches!(self.platform, "ios" | "android" | "macos"),
			camera: requested.camera && matches!(self.platform, "ios" | "android" | "macos"),
			location: requested.location && matches!(self.platform, "ios" | "android" | "macos"),
			widgets: requested.widgets && matches!(self.platform, "ios" | "android" | "macos"),
			notifications: requested.notifications
				&& matches!(
					self.platform,
					"ios" | "macos" | "android" | "linux" | "windows"
				),
			network: requested.network
				&& matches!(
					self.platform,
					"ios" | "macos" | "android" | "linux" | "windows"
				),
			websocket: requested.websocket
				&& matches!(
					self.platform,
					"ios" | "macos" | "android" | "linux" | "windows"
				),
			secrets: requested.secrets && matches!(self.platform, "ios" | "macos" | "android"),
			biometrics: requested.biometrics
				&& matches!(self.platform, "ios" | "macos" | "android"),
			share: requested.share && matches!(self.platform, "ios" | "macos" | "android"),
			picker: requested.picker
				&& matches!(
					self.platform,
					"ios" | "macos" | "android" | "linux" | "windows"
				),
			clipboard: requested.clipboard && matches!(self.platform, "ios" | "macos" | "android"),
			audio: requested.audio
				&& matches!(
					self.platform,
					"ios" | "android" | "macos" | "linux" | "windows" | "web"
				),
			video: requested.video
				&& matches!(
					self.platform,
					"ios" | "android" | "macos" | "linux" | "windows" | "web"
				),
			svg: requested.svg
				&& matches!(
					self.platform,
					"ios" | "android" | "macos" | "linux" | "windows"
				),
			// ほかの OS は、画像の展開を OS に任せる。
			png: requested.png && self.platform == "linux",
			jpeg: requested.jpeg && self.platform == "linux",
			gif: requested.gif && self.platform == "linux",
			webp: requested.webp && self.platform == "linux",
			native: native(self.platform, requested.native),
		};
		let strip = match mode {
			Optimization::Debug => "none",
			Optimization::Balanced | Optimization::Size => "symbols",
			Optimization::Speed => "debuginfo",
		};

		self.env
			.push(("CARGO_PROFILE_RELEASE_STRIP".into(), strip.into()));

		match mode {
			// 出力先を変えないように release のまま、調べるための設定だけを足す。
			Optimization::Debug => {
				self.env
					.push(("CARGO_PROFILE_RELEASE_OPT_LEVEL".into(), "1".into()));
				self.env
					.push(("CARGO_PROFILE_RELEASE_DEBUG".into(), "full".into()));
				self.env.push((
					"CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS".into(),
					"true".into(),
				));
				self.env.push((
					"CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS".into(),
					"true".into(),
				));
			}
			Optimization::Size => {
				self.env
					.push(("CARGO_PROFILE_RELEASE_OPT_LEVEL".into(), "z".into()));
				self.env
					.push(("CARGO_PROFILE_RELEASE_LTO".into(), "fat".into()));
				self.env
					.push(("CARGO_PROFILE_RELEASE_CODEGEN_UNITS".into(), "1".into()));
			}
			Optimization::Speed => {
				self.env
					.push(("CARGO_PROFILE_RELEASE_OPT_LEVEL".into(), "3".into()));
				self.env
					.push(("CARGO_PROFILE_RELEASE_LTO".into(), "thin".into()));
			}
			// 実測で選んだ標準。大きな一覧の速さを保てる中で、一番小さい組み合わせ。
			// ホストはキャッシュするので、時間がかかるのは使う機能が変わったときだけ。
			Optimization::Balanced => {
				self.env
					.push(("CARGO_PROFILE_RELEASE_OPT_LEVEL".into(), "s".into()));
				self.env
					.push(("CARGO_PROFILE_RELEASE_LTO".into(), "fat".into()));
				self.env
					.push(("CARGO_PROFILE_RELEASE_CODEGEN_UNITS".into(), "1".into()));
			}
		}

		// UIKit と AppKit の入口では配布時も Rust の panic を捕捉して借用を解く。
		if matches!(self.platform, "ios" | "macos") {
			self.env
				.push(("CARGO_PROFILE_RELEASE_PANIC".into(), "unwind".into()));
		} else if !matches!(mode, Optimization::Debug) {
			self.env
				.push(("CARGO_PROFILE_RELEASE_PANIC".into(), "abort".into()));
		}
	}

	/// 配布版はビルドした場所を残さない。debug は調べるために実際の場所を残す。
	pub(super) fn remaps_paths(&self) -> bool {
		!matches!(self.optimize, None | Some(Optimization::Debug))
	}

	/// 記号を除く Web 配布版だけ、リンク後にアドレス用の余分なバイトを詰める。
	/// デバッグ情報はコードの位置に依存するので、調査用のビルドには適用しない。
	pub(super) fn wasm_link_flag(&self) -> Option<&'static str> {
		match (self.platform, self.optimize) {
			("web", Some(Optimization::Balanced | Optimization::Size)) => {
				Some("-Clink-arg=--compress-relocations")
			}
			_ => None,
		}
	}

	/// Cargo とキャッシュの両方で同じ順序の機能名を使う。
	pub(super) fn cargo_features(&self) -> String {
		if self.optimize.is_none() {
			return "development".into();
		}

		let mut features = String::from("packaged");

		if self.features.storage {
			features.push_str(",storage");
		}

		if self.features.files {
			features.push_str(",files");
		}

		if self.features.haptics {
			features.push_str(",haptics");
		}

		if self.features.notifications {
			features.push_str(",notifications");
		}

		if self.features.camera {
			features.push_str(",camera");
		}

		if self.features.location {
			features.push_str(",location");
		}

		for (used, name) in [
			(self.features.network, ",network"),
			(self.features.websocket, ",websocket"),
			(self.features.secrets, ",secrets"),
			(self.features.biometrics, ",biometrics"),
			(self.features.share, ",share"),
			(self.features.picker, ",picker"),
			(self.features.clipboard, ",clipboard"),
			(self.features.svg, ",svg"),
			(self.features.png, ",png"),
			(self.features.jpeg, ",jpeg"),
			(self.features.gif, ",gif"),
			(self.features.webp, ",webp"),
		] {
			if used {
				features.push_str(name);
			}
		}

		if self.features.audio {
			features.push_str(",audio");
		}

		if self.features.video {
			features.push_str(",video");
		}

		if self.features.widgets {
			features.push_str(",widgets");
		}

		if self.features.native.any() {
			features.push_str(",native");
		}

		if self.features.native.mac {
			features.push_str(",mac");
		}

		// Windows と Linux は、画像の変換を含む写真の処理を別に選ぶ。
		if self.features.native.photos && matches!(self.platform, "linux" | "windows") {
			features.push_str(",photos");
		}

		features
	}
}
