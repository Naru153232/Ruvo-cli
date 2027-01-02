//! CLI のコマンド一覧、引数とヘルプ。

use crate::platform::{LaunchOptions, Platform};
use crate::{cache, language, verification};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

/// コマンドライン全体。
#[derive(Parser)]
#[command(name = "ruvo", version = env!("RUVO_VERSION_TEXT"), about = "Ruvo development tools")]
pub struct Cli {
	#[command(subcommand)]
	pub command: Command,
	/// Location of the Ruvo source (default: where this ruvo was built)
	#[arg(long, env = "RUVO_SOURCE", global = true)]
	pub source: Option<PathBuf>,
	/// Approve installing missing tools without asking
	#[arg(short, long, global = true)]
	pub yes: bool,
	/// Package manager for the app dependencies (default: detected from package.json and lock files)
	#[arg(long, global = true, value_parser = crate::package_manager::NAMES)]
	pub package_manager: Option<String>,
}

/// サブコマンド。
#[derive(Subcommand)]
pub enum Command {
	/// Create a Hello Ruvo project; without a name, use the current folder
	Init {
		/// Folder to create; if it exists, initialize inside it
		#[arg(conflicts_with = "root")]
		name: Option<PathBuf>,
		#[arg(long, default_value = ".")]
		root: PathBuf,
	},
	/// After type checking, render the screen without a window and test buttons and text
	Test(verification::Test),
	/// Show the size of transformed files and release JavaScript
	Inspect {
		#[command(flatten)]
		project: verification::Project,
		#[arg(long)]
		json: bool,
	},
	/// Measure app transform time, excluding type check and rendering
	Benchmark {
		#[command(flatten)]
		project: verification::Project,
		#[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..=10000))]
		iterations: u32,
		#[arg(long)]
		json: bool,
	},
	/// Delete files in the default dist that are unchanged since generation
	Clean {
		platform: Option<Platform>,
		#[arg(long, default_value = ".")]
		root: PathBuf,
		/// Show targets without deleting
		#[arg(long)]
		dry_run: bool,
	},
	/// List cached hosts, usage, or old generations to clean up
	Cache(cache::Options),
	/// Format TS / JS in src and ruvo.config.ts with the TypeScript language service
	Format {
		#[arg(long, default_value = ".")]
		root: PathBuf,
		/// Check whether formatting is needed without changing files
		#[arg(long)]
		check: bool,
	},
	/// Update the ruvo CLI itself to the latest version
	Upgrade,
	// `upgrade` の直後に起動役が呼ぶ。ヘルプには出さない。
	#[command(hide = true)]
	Consolidate,
	/// Update the ruvo SDK of a generated project to the latest version
	Update {
		#[arg(long, default_value = ".")]
		root: PathBuf,
	},
	/// Type check TypeScript including unused declarations and missing returns
	Lint {
		#[command(flatten)]
		project: verification::Project,
		/// Output results and diagnostics as JSON
		#[arg(long)]
		json: bool,
	},
	/// Show names and identifiers of available virtual devices
	Devices {
		platform: Option<Platform>,
		#[arg(long)]
		json: bool,
	},
	/// Diagnose development tools and SDKs
	Doctor {
		platform: Option<Platform>,
		#[arg(long)]
		json: bool,
	},
	/// Check TypeScript types, TSX and CSS, and dependencies
	Check {
		/// Migrate ruvo.config.ts to platform sections
		#[arg(long)]
		fix: bool,
		#[arg(long, default_value = ".")]
		root: PathBuf,
		#[arg(long)]
		entry: Option<String>,
		/// Output results and diagnostics as JSON
		#[arg(long)]
		json: bool,
	},
	/// Build an app that does not connect to the development server
	Build {
		// 省略した場合は、端末の一覧から選ぶ。
		platform: Option<Platform>,
		#[arg(long, default_value = ".")]
		root: PathBuf,
		#[arg(long)]
		entry: Option<String>,
		/// Output directory inside the project (default: dist/<platform>)
		#[arg(long)]
		out_dir: Option<PathBuf>,
		/// Private folder inside the project for the JS source map and the file digests of this build
		#[arg(long)]
		symbols: Option<PathBuf>,
		#[arg(long, value_enum)]
		optimize: Option<cache::Optimization>,
		/// Output format (apk for Android, app for macOS and iOS Simulator, html for Web)
		#[arg(long)]
		format: Option<String>,
		/// Create the store submission format (AAB for Android, IPA for iOS), signed with the given key
		#[arg(long)]
		release: bool,
		/// Upload the release build to App Store Connect or Google Play
		#[arg(long, requires = "release")]
		submit: bool,
		/// Install the build on a connected device and open it, without a development server
		#[arg(long, conflicts_with = "release")]
		install: bool,
		/// Device name or ID for --install (without a value: choose from a list)
		#[arg(
			long,
			short = 'd',
			requires = "install",
			num_args = 0..=1,
			default_missing_value = ""
		)]
		device: Option<String>,
		/// Google Play track to upload to
		#[arg(long, default_value = "internal", requires = "submit")]
		track: String,
		/// Output results and diagnostics as JSON
		#[arg(long)]
		json: bool,
	},
	/// Add ruvo and other tools to the terminal PATH, with your permission
	Path,
	/// Choose the display language of this CLI
	Language {
		/// The language (omit to choose with the arrow keys)
		#[arg(value_parser = language::values())]
		language: Option<String>,
	},
	/// Show the CLI version
	Version,
	/// Precompile the engine and save it to the cache
	Setup { platforms: Vec<Platform> },
	/// Launch the cached engine and update the screen on every save
	Dev {
		/// Give several to apply each save to all of them
		platforms: Vec<Platform>,
		/// The app project
		#[arg(long, default_value = ".")]
		root: PathBuf,
		/// The first file to run (relative to the project)
		#[arg(long)]
		entry: Option<String>,
		/// Forbid a first build and use only artifacts already set up
		#[arg(long)]
		frozen: bool,
		#[command(flatten)]
		options: LaunchOptions,
	},
}

impl Command {
	/// 始める前に、表示言語を尋ねてよいかを返す。出力を機械が読む場合は尋ねない。
	pub fn asks_language(&self) -> bool {
		match self {
			Command::Language { .. }
			| Command::Version
			| Command::Upgrade
			| Command::Consolidate => false,
			Command::Inspect { json, .. }
			| Command::Benchmark { json, .. }
			| Command::Lint { json, .. }
			| Command::Devices { json, .. }
			| Command::Doctor { json, .. }
			| Command::Check { json, .. }
			| Command::Build { json, .. } => !json,
			Command::Test(test) => !test.json,
			_ => true,
		}
	}

	/// 実行の前に npm の依存が必要なコマンドなら、アプリの場所。
	pub fn app_root(&self) -> Option<&Path> {
		match self {
			Command::Inspect { project, .. }
			| Command::Benchmark { project, .. }
			| Command::Lint { project, .. } => Some(&project.root),
			Command::Test(test) => Some(&test.project.root),
			Command::Check { root, .. }
			| Command::Build { root, .. }
			| Command::Dev { root, .. }
			| Command::Format { root, .. } => Some(root),
			_ => None,
		}
	}

	/// 始める前に、PATH の `ruvo` をまとめるコマンドか。JSON の出力中と `--frozen` はしない。
	pub fn consolidates(&self) -> bool {
		match self {
			Command::Dev { frozen, .. } => !frozen,
			Command::Setup { .. } | Command::Update { .. } => true,
			Command::Test(test) => !test.json,
			Command::Build { json, .. }
			| Command::Check { json, .. }
			| Command::Lint { json, .. }
			| Command::Doctor { json, .. } => !json,
			_ => false,
		}
	}

	/// アプリを起動・コンパイル・チェックするコマンドで、開発版の表示を足してよいか。
	pub fn announces_version(&self) -> bool {
		match self {
			Command::Dev { .. } | Command::Setup { .. } => true,
			Command::Inspect { json, .. }
			| Command::Benchmark { json, .. }
			| Command::Lint { json, .. }
			| Command::Check { json, .. }
			| Command::Build { json, .. } => !json,
			Command::Test(test) => !test.json,
			_ => false,
		}
	}

	/// 失敗も JSON で返すコマンドなら、その名前。
	pub fn json_name(&self) -> Option<&'static str> {
		match self {
			Command::Check { json: true, .. } => Some("check"),
			Command::Lint { json: true, .. } => Some("lint"),
			Command::Build { json: true, .. } => Some("build"),
			Command::Test(test) if test.json => Some("test"),
			_ => None,
		}
	}
}
