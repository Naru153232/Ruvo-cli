//! `ruvo` コマンドの入口と引数の定義。

// 出力の置き換えのマクロを使えるように、ほかのモジュールより先に読み込む。
#[macro_use]
mod i18n;
mod args;
mod branding;
mod cache;
mod choose;
mod config;
mod consolidate;
mod deps;
mod dev;
mod devices;
mod diagnostic;
mod doctor;
mod env_file;
mod icons;
mod install;
mod keys;
mod language;
mod last;
mod links;
mod listener;
mod native;
mod optimize;
mod output;
mod package;
mod package_manager;
mod platform;
mod pnp;
mod project;
mod report;
mod server;
mod signing;
mod store;
mod styles;
mod symbols;
mod typecheck;
mod updates;
mod upgrade;
mod verification;
mod watch;

use std::path::Path;

use anyhow::{Context, Result, ensure};
use args::{Cli, Command};
use clap::{CommandFactory, FromArgMatches};

use platform::{LaunchOptions, Platform};

/// 失敗は1行で表示して終了コード 1 にする。
fn main() {
	// 導入した直後の、端末を開き直す前でも道具が見つかるようにする。スレッドを作る前に行う。
	install::refresh_path();

	let matches = i18n::localize(Cli::command()).get_matches();
	let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
	let json = cli.command.json_name();

	// 初回は表示言語を尋ねる。自動実行(`--yes`)と、表示に関係のないコマンドでは尋ねない。
	if !cli.yes && cli.command.asks_language() {
		language::ask_first();
	}

	// 別の方法で入れた `ruvo` があれば、新しい方にまとめてから実行する。
	if cli.command.consolidates() && std::env::var_os("RUVO_NO_UPDATE").is_none() {
		consolidate::run(false);
	}

	if let Err(error) = run(cli) {
		if let Some(types) = error.downcast_ref::<report::TypeErrors>() {
			// 読み取れない形の出力でも失われないように、JSON の場合も原文を残す。
			if json.is_some() {
				eprint!("{}", types.output);
			} else {
				print!("{}", types.output);
			}
		}

		if let Some(command) = json {
			report::failure(command, &error);
		}

		eprintln!("Error: {error:#}");
		std::process::exit(1);
	}
}

/// サブコマンドを実行する。
fn run(cli: Cli) -> Result<()> {
	// npm で配る本体は、ビルドした PC の場所を持たない。クローンから入れた本体も、
	// 元の場所が消えていれば空にする。空のときは、同じ版の SDK を取得して使う。
	let automatic = cli.source.is_none();
	let source = cli.source.unwrap_or_else(|| {
		// 配布用の本体にビルドした PC の場所が残らないよう、場所は分岐の中でだけ参照する。
		if option_env!("RUVO_DISTRIBUTION").is_none() {
			let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

			if built.join("packages/ruvo/src/index.ts").is_file() {
				return built;
			}
		}

		Default::default()
	});
	if automatic {
		upgrade::before_launch(&cli.command, &source);
	}

	// 手元で入れた開発版は、配布版と取り違えないように版を一度示す。
	// 更新で再起動した場合も、新しい本体がここで一度だけ出す。
	if option_env!("RUVO_DISTRIBUTION").is_none() && cli.command.announces_version() {
		eprintln!("Using ruvo {}", env!("RUVO_VERSION_TEXT"));
	}

	let yes = cli.yes;

	if let Some(name) = cli.package_manager {
		package_manager::choose(name);
	}

	// 型検査と起動の前に、アプリの npm の依存をそろえる。
	if let Some(root) = cli.command.app_root()
		&& !matches!(&cli.command, Command::Dev { frozen: true, .. })
		&& !matches!(&cli.command, Command::Test(test) if test.frozen)
	{
		deps::ensure_installed(root, &source)?;
		deps::update_sdk(root, &source);
	}
	// 雛形の生成と診断は、Rust やソースが未導入の状態でも実行できる。
	// `needs` は、始める前に導入を尋ねる対象。JSON の出力中は尋ねないので空にする。
	let build_env = |needs: Option<(&Path, &[Platform])>| -> Result<_> {
		// ソースがなければ、同じ版を取得する。
		let source = if source.as_os_str().is_empty() {
			deps::sdk_source()?
		} else {
			source.clone()
		};
		let source = source
			.canonicalize()
			.with_context(|| format!("{} does not exist", source.display()))?;

		if let Some((root, platforms)) = needs {
			doctor::ensure_tools(root, &source, platforms, true, yes);
		}

		let toolchain = cache::Toolchain::detect(&source)?;
		let home = cache::ruvo_home()?;
		let lease = cache::active(&home)?;

		Ok((source, home, toolchain, lease))
	};

	match cli.command {
		Command::Clean {
			root,
			platform,
			dry_run,
		} => return package::clean(&root, platform, dry_run),
		Command::Cache(options) => return options.run(&cache::ruvo_home()?),
		Command::Format { root, check } => return project::format(&root, &source, check),
		Command::Upgrade => return upgrade::run(),
		Command::Consolidate => consolidate::run(true),
		Command::Update { root } => {
			if automatic {
				upgrade::before_update(&source);
			}
			return project::update(&root, &source);
		}
		Command::Lint { project, json } => {
			if !json {
				doctor::ensure_tools(&project.root, &source, &[], false, yes);
			}

			project::lint(&project.root, &source, &project.entry()?)?;

			if json {
				report::success("lint", serde_json::json!({}));
			}

			return Ok(());
		}
		Command::Init { name, root } => {
			return match name {
				// まだない名前はフォルダーから作り、既にあるフォルダーは中を初期化する。
				Some(name) if name.symlink_metadata().is_err() => project::create(&name, &source),
				Some(name) => project::init(&name, &source),
				None => project::init(&root, &source),
			};
		}
		Command::Test(test) => {
			let needs: (&Path, &[Platform]) = (&test.project.root, &[Platform::Headless]);
			let (source, home, toolchain, _lease) = build_env((!test.json).then_some(needs))?;
			let (_, files) = test.project.checked(&source)?;
			let target = prepare(
				&home,
				&source,
				&toolchain,
				Platform::Headless,
				test.frozen,
				&LaunchOptions::default(),
			)?;

			return test.run(&target.artifact, files);
		}
		Command::Inspect { project, json } => return project.inspect(&source, json),
		Command::Benchmark {
			project,
			iterations,
			json,
		} => return project.benchmark(&source, iterations, json),
		Command::Check {
			root,
			entry,
			json,
			fix,
		} => {
			let migration = config::migrate(&root, fix, json)?;
			if !json {
				doctor::ensure_tools(&root, &source, &[], false, yes);
			}

			let entry = config::Config::entry_of(&root, entry)?;

			project::check(&root, &source, &entry)?;

			if json {
				let mut data = serde_json::json!({});
				if migration {
					data["configMigration"] = if fix { "applied" } else { "available" }.into();
				}
				report::success("check", data);
			}

			return Ok(());
		}
		Command::Devices { platform, json } => return devices::list(platform, json),
		Command::Doctor { platform, json } => return doctor::run(&source, platform, json, yes),
		Command::Build {
			platform,
			root,
			entry,
			out_dir,
			symbols,
			optimize,
			format,
			release,
			submit,
			track,
			install: to_device,
			device,
			json,
		} => {
			let platform = match platform {
				Some(platform) => platform,
				None => {
					ensure!(
						!json && install::interactive(),
						"Give a target, for example: ruvo build web"
					);
					let config = config::Config::load(&root)?;

					// 指定した操作と形式に使える対象だけを並べる。
					choose::platform(&config, |platform| {
						let mobile = matches!(platform, Platform::Ios | Platform::Android);

						(mobile || !(to_device || release))
							&& match format.as_deref() {
								Some(format) if release => {
									package::check_release_format(platform, format).is_ok()
								}
								format => package::check_format(platform, format).is_ok(),
							}
					})?
				}
			};
			let mut config = config::Config::load_build(&root, platform, release)?;

			config.check_platform(platform)?;
			platform.check_host()?;
			// ストア向けは形式が決まっているので、確認用の形式とは別に調べる。
			match format.as_deref() {
				Some(format) if release => package::check_release_format(platform, format)?,
				format => package::check_format(platform, format)?,
			}

			if let Some(optimize) = optimize {
				config.build.optimize = optimize;
			}

			// 端末がなければ、時間のかかる処理の前に知らせる。
			let device = to_device
				.then(|| platform::deploy::find(platform, device.as_deref()))
				.transpose()?;
			let mut release = release
				.then(|| {
					let options = signing::ReleaseOptions {
						submit,
						interactive: !json && install::interactive(),
					};

					signing::Release::resolve(&root, platform, &config, options)
				})
				.transpose()?;

			if let Some(device) = device.as_ref().filter(|_| platform == Platform::Ios) {
				release = Some(signing::Release::install_ios(
					&root,
					&config,
					&device.id,
					!json && install::interactive(),
				)?);
			}

			let platforms = [platform];
			let needs: (&Path, &[Platform]) = (&root, &platforms);
			let (source, home, toolchain, _lease) = build_env((!json).then_some(needs))?;
			let entry = entry
				.or_else(|| config.entry.clone())
				.unwrap_or_else(|| config::DEFAULT_ENTRY.to_owned());
			let request = package::Request {
				release,
				device_abi: device.as_ref().and_then(|device| device.abi),
				platform,
				root,
				entry,
				out_dir,
				symbols,
				config,
			};

			let (bytes, path) = request.build(&source, &home, &toolchain)?;

			if let Some(release) = request.release.as_ref().filter(|_| submit) {
				release.submit(&path, request.config.identifier(platform), &track)?;

				if !json {
					println!("Submitted to the store");
				}
			}

			if let Some(device) = &device {
				device.install(&path, request.config.identifier(platform))?;

				if !json {
					println!("Installed on the device");
				}
			}

			if json {
				report::success(
					"build",
					serde_json::json!({
						"platform": platform.name(),
						"path": path.to_string_lossy(),
						"bytes": bytes,
					}),
				);
			} else {
				println!(
					"Created {} ({bytes} bytes) {}",
					platform.name(),
					path.display()
				);
			}
		}
		Command::Path => install::offer_path(yes),
		Command::Language { language } => language::run(language.as_deref())?,
		Command::Version => println!("ruvo {}", env!("RUVO_VERSION_TEXT")),
		Command::Setup { mut platforms } => {
			let config = config::Config::default();

			if platforms.is_empty() && !yes && install::interactive() {
				platforms.push(choose::platform(&config, |_| true)?);
			}

			let platforms = config.targets(platforms)?;

			// 複数の対象の途中で止まらないよう、準備の前にすべて調べる。
			platforms
				.iter()
				.try_for_each(|platform| platform.check_host())?;
			let (source, home, toolchain, _lease) = build_env(Some((Path::new("."), &platforms)))?;

			for platform in platforms {
				let driver = platform.driver(None)?;

				match cache::setup(&home, &source, &toolchain, driver.as_ref())? {
					cache::Setup::Cached(path) => println!("Ready: {}", path.display()),
					cache::Setup::Built(path) => println!("Saved: {}", path.display()),
				}
			}
		}
		Command::Dev {
			platforms,
			root,
			entry,
			frozen,
			mut options,
		} => {
			config::migrate_at_start(&root, frozen)?;
			let config = config::Config::load(&root)?;

			options.skip_browser = !config.development.open_browser && options.browser.is_none();
			let mut last = last::Last::load(cache::ruvo_home().ok(), &root);

			last.apply(&mut options);
			let unspecified = platforms.is_empty();
			let mut platforms = last.platforms(platforms, &config);
			// 端末を一覧から選ぶには、iOS か Android が 1 つ必要。
			let choose_device = options.device.as_deref() == Some("");
			let mobiles = platforms
				.iter()
				.filter(|platform| matches!(platform, Platform::Ios | Platform::Android))
				.count();

			if unspecified
				&& (platforms.is_empty() || (choose_device && mobiles != 1))
				&& !yes
				&& install::interactive()
			{
				platforms = vec![choose::platform(&config, |platform| {
					!choose_device || matches!(platform, Platform::Ios | Platform::Android)
				})?];
			}

			let platforms = config.targets(platforms)?;

			platforms
				.iter()
				.try_for_each(|platform| platform.check_host())?;

			// 準備には時間がかかるので、端末は先に選んでもらう。
			if options.device.as_deref() == Some("") {
				options.device = Some(devices::choose(&platforms)?);
			}

			let (source, home, toolchain, _lease) = build_env(Some((&root, &platforms)))?;
			let targets = platforms
				.iter()
				.map(|&platform| prepare(&home, &source, &toolchain, platform, frozen, &options))
				.collect::<Result<Vec<_>>>()?;

			last.save(&platforms, options.device.as_deref());
			let entry = entry
				.or_else(|| config.entry.clone())
				.unwrap_or_else(|| config::DEFAULT_ENTRY.to_owned());
			let root = root
				.canonicalize()
				.with_context(|| format!("{} does not exist", root.display()))?;

			dev::run(
				&root,
				&source,
				&entry,
				&targets,
				&options,
				config.development,
			)?;
		}
	}

	Ok(())
}

/// キャッシュが有効なら再利用し、明示的に禁止していなければ初回だけ準備する。
fn prepare(
	home: &Path,
	source: &Path,
	toolchain: &cache::Toolchain,
	platform: Platform,
	frozen: bool,
	options: &LaunchOptions,
) -> Result<dev::Target> {
	let driver = platform.driver(Some(options))?;
	let mut build = driver.build(toolchain)?;

	build.configure_development();
	let key = cache::engine_key(source, toolchain, &build)?;
	let artifact = match cache::lookup(home, &build, &key) {
		Some(path) => path,
		None if frozen => anyhow::bail!("No cache. Run ruvo setup {}", platform.name()),
		None => {
			let target = match driver.device_name(options) {
				Some(device) => format!("{} ({device})", platform.name()),
				None => platform.name().to_string(),
			};

			eprintln!("Preparing the engine for {target}");

			match cache::setup(home, source, toolchain, driver.as_ref())? {
				cache::Setup::Cached(path) | cache::Setup::Built(path) => path,
			}
		}
	};

	Ok(dev::Target {
		platform,
		driver,
		artifact,
	})
}
