//! `ruvo dev` の本体。監視・変換・送信は全プラットフォーム共通。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::keys::{self, Command, Keys};
use crate::native::{self, NativeCode};
use crate::platform::{App, Driver, LaunchOptions, Platform};
use crate::server::{Event, Server};
use crate::typecheck::Checker;
use crate::watch::Changes;
use anyhow::{Result, bail};
use ruvo_compiler::{Compiler, PublicEnv, UpdateSet, WidgetDefinition};
use ruvo_protocol::{EngineMessage, ServerMessage, Update};

/// 監視と通信を確認する間隔。
const TICK: Duration = Duration::from_millis(25);
/// 保存の直後だけ短く待ち、端末からの応答を速やかに処理する。
const ACTIVE_TICK: Duration = Duration::from_millis(3);

/// 起動する相手。
pub struct Target {
	pub platform: Platform,
	pub driver: Box<dyn Driver>,
	pub artifact: PathBuf,
}

/// 端末に絶対パスを渡さず、起動し直しても同じプロジェクトを識別する。
fn project_scope(root: &Path) -> Result<String> {
	use sha2::{Digest, Sha256};
	let path = root.canonicalize()?;
	let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());

	Ok(format!("{digest:x}"))
}

/// アプリを起動し、Ctrl+C まで、保存のたびに差分を送る。
///
/// 端末で操作できる場合は、アプリが終了しても、もう一度開かれるまで待つ。
/// 端末でない場合は、全部終了したら dev も終わる。
pub fn run(
	root: &Path,
	source: &Path,
	entry: &str,
	targets: &[Target],
	options: &LaunchOptions,
	development: crate::config::Development,
) -> Result<()> {
	let stop = Arc::new(AtomicBool::new(false));
	let flag = stop.clone();

	ctrlc::set_handler(move || flag.store(true, Ordering::SeqCst))?;

	// 最初の変換中の保存を取りこぼさないように、監視を先に始める。
	let mut changes = development
		.hot_reload
		.then(|| Changes::watch(root))
		.transpose()?;
	// 開発では `.env.local` も読む。値の変更は、起動し直すと反映する。
	let settings = app_settings(root)?;
	let mut state = State::new(root, source, entry, development.preserve_state, settings);

	state.compile(&[]);

	let mut server = Server::start()?;
	let mut apps = Vec::new();
	let mut options = options.clone();

	options.storage_scope = project_scope(root)?;

	let all: Vec<&Target> = targets.iter().collect();
	// ネイティブコードに誤りがあっても画面の開発は始められるように、共用のホストで続ける。
	let artifacts = match state.develop(source, &all) {
		Ok(artifacts) => artifacts,
		Err(error) => {
			eprintln!("{error:#}\nStarting without native code");
			targets.iter().map(|item| item.artifact.clone()).collect()
		}
	};

	for (target, artifact) in all.into_iter().zip(&artifacts) {
		apps.push(launch(root, target, artifact, &server, &options)?);
	}

	eprintln!("Waiting for the Engine to connect (Ctrl+C to quit)");

	let keys = Keys::start();

	if keys.is_some() {
		eprintln!(
			"Press r to reload, R to recompile and restart the app, c to recompile, h for help, q to quit"
		);
	}

	let mut failure = None;
	let mut updated = Instant::now();

	while !stop.load(Ordering::SeqCst) && !apps.is_empty() {
		let interval = if updated.elapsed() < Duration::from_millis(120) {
			ACTIVE_TICK
		} else {
			TICK
		};
		let paths = match &mut changes {
			Some(watcher) => watcher.poll(interval)?,
			None => {
				std::thread::sleep(interval);
				None
			}
		};

		if let Some(paths) = paths {
			if paths.contains(&root.join(ruvo_compiler::CONFIG_FILE)) {
				eprintln!("Restart ruvo dev to reload ruvo.config.ts");
			} else if [".env", ".env.local"]
				.iter()
				.any(|file| paths.contains(&root.join(file)))
			{
				if keys.is_some() {
					eprintln!("Press c to reload .env");
				} else {
					eprintln!("Restart ruvo dev to reload .env");
				}
			}

			send_changes(&mut state, &mut server, &paths);
			restart(&mut state, source, &server, &options, &mut apps)?;
			updated = Instant::now();
		}

		while let Some(command) = keys.as_ref().and_then(Keys::next) {
			match command {
				Command::Reload => {
					eprintln!("Reloading");
					reload(&mut state, &mut server);
				}
				Command::Restart => {
					eprintln!("Recompiling everything and restarting the app");
					recompile_and_relaunch(
						&mut state,
						source,
						entry,
						&mut server,
						&options,
						&mut apps,
					);
					updated = Instant::now();
				}
				Command::Recompile => {
					eprintln!("Recompiling everything");
					if recompile(&mut state, source, entry, &mut server) {
						restart(&mut state, source, &server, &options, &mut apps)?;
					}
					updated = Instant::now();
				}
				Command::Help => keys::help(),
				Command::Quit => stop.store(true, Ordering::SeqCst),
			}
		}

		let closed: Vec<&str> = apps
			.iter()
			.filter(|running| running.closed)
			.map(|running| running.target.platform.name())
			.collect();

		// 終了したアプリがもう一度開かれたら、保存済みの内容から作り直して送る。
		if handle_events(&mut state, &mut server, &closed) {
			eprintln!("The app was opened again. Recompiling");

			if rebuild(&mut state, source, entry, &mut server, false) {
				restart(&mut state, source, &server, &options, &mut apps)?;
			}

			updated = Instant::now();
		}

		reap(&mut apps, &mut failure, &stop, keys.is_some())?;
	}

	match failure {
		Some(status) => bail!("The app crashed ({status})"),
		None => Ok(()),
	}
}

/// アプリのコードと一緒に Engine へ渡す設定。
#[derive(Default)]
struct AppSettings {
	public_env: PublicEnv,
	allow_http: bool,
}

/// 開発で使う公開の環境変数と、通信の設定を読む。
fn app_settings(root: &Path) -> Result<AppSettings> {
	let config = crate::config::Config::load(root)?;
	let mode = crate::env_file::Mode::Development;

	Ok(AppSettings {
		public_env: crate::env_file::load(root, &config, mode)?,
		allow_http: config.allow_http,
	})
}

/// 最後に成功した内容の全件を送り、画面を最初の状態から表示し直す。
fn reload(state: &mut State, server: &mut Server) {
	if !server.has_clients() {
		eprintln!("No Engine is connected");
		return;
	}

	let Some(snapshot) = state.compiler.snapshot() else {
		eprintln!("Nothing to reload yet. Fix the error first");
		return;
	};

	state.rev += 1;
	let mut update = snapshot.into_update(state.rev);

	update.reset_state = true;
	update.full_assets = true;
	server.send(None, &ServerMessage::Update(update).to_json());

	// 直っていないエラーの表示は残す。
	if state.diagnostic.is_some() {
		server.send(None, &state.diagnostic_json());
	}
}

/// 再コンパイルで全件を送信済み。再起動を要するホストだけを起動し直す。
fn relaunch(root: &Path, server: &Server, options: &LaunchOptions, apps: &mut [Running<'_>]) {
	for running in apps
		.iter_mut()
		.filter(|running| running.target.platform != Platform::Web)
	{
		// 同じ端末で二つ動かさないように、先に古いものを終わらせる。
		running.app = None;

		match launch(root, running.target, &running.artifact, server, options) {
			Ok(started) => *running = started,
			Err(error) => eprintln!(
				"Cannot restart {}: {error:#}\nPress R to try again",
				running.target.platform.name()
			),
		}
	}
}

/// 全部を作り直してから、アプリを起動し直す。変換に失敗した場合は、動いているアプリを残す。
fn recompile_and_relaunch(
	state: &mut State,
	source: &Path,
	entry: &str,
	server: &mut Server,
	options: &LaunchOptions,
	apps: &mut [Running<'_>],
) {
	if !recompile(state, source, entry, server) {
		return;
	}

	let targets: Vec<&Target> = apps.iter().map(|running| running.target).collect();

	// ネイティブコードの変更の有無にかかわらず、ホストも用意し直す。
	match state.develop(source, &targets) {
		Ok(artifacts) => {
			for (running, artifact) in apps.iter_mut().zip(artifacts) {
				running.artifact = artifact;
			}
		}
		Err(error) => eprintln!("{error:#}\nContinuing with the previous native code"),
	}

	relaunch(&state.root, server, options, apps);
}

/// 変換の保存分を捨てて全部を作り直し、`.env` も読み直す。
///
/// 成功すれば true。失敗した場合は前の画面を保つ。ホストの作り直しは呼び出し側で行う。
fn recompile(state: &mut State, source: &Path, entry: &str, server: &mut Server) -> bool {
	rebuild(state, source, entry, server, true)
}

/// [`recompile`] の本体。`reset` が false なら、画面の状態を保ったまま送る。
fn rebuild(
	state: &mut State,
	source: &Path,
	entry: &str,
	server: &mut Server,
	reset: bool,
) -> bool {
	let started = Instant::now();
	let settings = match app_settings(&state.root) {
		Ok(settings) => settings,
		Err(error) => {
			eprintln!("{error:#}");
			return false;
		}
	};
	// 保存分がなくても失敗ではないので、結果は見ない。
	let _ = std::fs::remove_dir_all(crate::project::compiler_cache(&state.root));
	let mut next = State::new(&state.root, source, entry, state.preserve_state, settings);

	next.rev = state.rev;

	let Some(mut update) = next.compile(&[]) else {
		state.diagnostic = next.diagnostic;
		server.send(None, &state.diagnostic_json());
		return false;
	};

	// 作り直すと前の内容を忘れるので、なくなったものをここで調べる。
	if let Some(before) = state.compiler.snapshot() {
		update.removed = missing_ids(&before, &update);
	}

	// ネイティブコードや最後のウィジェットを外したときも、ホストを作り直す。
	next.native_changed |= !state.native.is_empty() || state.widgets != next.widgets;
	*state = next;
	update.reset_state = reset;
	update.full_assets = true;
	eprintln!(
		"Recompiled in {:.0} ms",
		started.elapsed().as_secs_f64() * 1000.0
	);
	server.send(None, &state.diagnostic_json());
	server.send(None, &ServerMessage::Update(update).to_json());

	true
}

/// `before` にあって `after` にない ID。残すと、消した CSS などが端末に残る。
fn missing_ids(before: &UpdateSet, after: &Update) -> Vec<String> {
	let kept: BTreeSet<&str> = after
		.modules
		.iter()
		.map(|module| module.id.as_str())
		.chain(after.styles.iter().map(|style| style.id.as_str()))
		.chain(after.assets.iter().map(|asset| asset.id.as_str()))
		.collect();

	before
		.modules
		.iter()
		.map(|module| &module.id)
		.chain(before.styles.iter().map(|style| &style.id))
		.chain(before.assets.iter().map(|asset| &asset.id))
		.filter(|id| !kept.contains(id.as_str()))
		.cloned()
		.collect()
}

/// 起動したアプリと、その相手。
struct Running<'a> {
	target: &'a Target,
	/// 起動に使った成果物。
	artifact: PathBuf,
	/// 起動し直しに失敗した相手は None。次にネイティブコードが変わったら起動する。
	app: Option<Box<dyn App>>,
	/// アプリが終了し、もう一度開かれるのを待っている。
	closed: bool,
}

/// 用意したホストを起動し、使わなくなった古いホストを消す。
fn launch<'a>(
	root: &Path,
	target: &'a Target,
	artifact: &Path,
	server: &Server,
	options: &LaunchOptions,
) -> Result<Running<'a>> {
	let app = target
		.driver
		.launch(artifact, &server.url(), &server.token, options)?;

	native::prune(root, target.platform.name(), artifact);
	Ok(Running {
		target,
		artifact: artifact.to_path_buf(),
		app: Some(app),
		closed: false,
	})
}

/// ネイティブコードが変わっていれば、ホストを作り直してアプリを起動し直す。
///
/// 成果物が変わらない相手は、そのまま動かし続ける。起動に失敗しても dev は終わらせない。
///
/// 動いているプロセスのネイティブコードは差し替えられないので、画面の状態は最初に戻る。
/// コンパイルできなければ、前のアプリを動かしたままにする。
fn restart(
	state: &mut State,
	source: &Path,
	server: &Server,
	options: &LaunchOptions,
	apps: &mut Vec<Running<'_>>,
) -> Result<()> {
	if !state.native_changed || state.diagnostic.is_some() {
		return Ok(());
	}

	let targets: Vec<&Target> = apps.iter().map(|running| running.target).collect();
	let artifacts = match state.develop(source, &targets) {
		Ok(artifacts) => artifacts,
		Err(error) => {
			eprintln!("{error:#}\nContinuing with the previous native code");
			return Ok(());
		}
	};

	let stale: Vec<bool> = apps
		.iter()
		.zip(&artifacts)
		.map(|(running, artifact)| running.app.is_none() || running.artifact != *artifact)
		.collect();

	if !stale.contains(&true) {
		return Ok(());
	}

	eprintln!("Native code changed, restarting the app");

	// 同じ端末で二つ動かさないように、先に古いものをすべて終わらせる。
	for (running, _) in apps.iter_mut().zip(&stale).filter(|(_, stale)| **stale) {
		running.app = None;
	}

	for ((running, artifact), stale) in apps.iter_mut().zip(&artifacts).zip(stale) {
		if !stale {
			continue;
		}

		match launch(&state.root, running.target, artifact, server, options) {
			Ok(started) => *running = started,
			Err(error) => eprintln!(
				"Cannot restart {}: {error:#}\nIt will start again the next time native code is saved",
				running.target.platform.name()
			),
		}
	}

	Ok(())
}

/// 変更を変換し、接続中の全 Engine に送る。
fn send_changes(state: &mut State, server: &mut Server, paths: &[PathBuf]) {
	let started = Instant::now();
	let before = state.diagnostic.take();
	let next = state.compile(paths);

	if before != state.diagnostic {
		server.send(None, &state.diagnostic_json());
	}

	let Some(update) = next else {
		return;
	};

	if !server.has_clients() {
		return;
	}

	eprintln!(
		"#{} sent: {} modules, {} styles, {} assets, {} removed (compiled in {:.0} ms)",
		update.rev,
		update.modules.len(),
		update.styles.len(),
		update.assets.len(),
		update.removed.len(),
		started.elapsed().as_secs_f64() * 1000.0
	);
	server.send(None, &ServerMessage::Update(update).to_json());
}

/// 新しい接続には全件を送り、返事は表示する。
///
/// `closed` のどれかがもう一度つながった場合は true を返す。
fn handle_events(state: &mut State, server: &mut Server, closed: &[&str]) -> bool {
	let mut reopened = false;

	for event in server.poll() {
		match event {
			Event::Joined(id, platform) => {
				eprintln!("Connected: {platform}");
				// 2 台目からは `ios 2` のように番号が付く。
				reopened |= platform
					.split(' ')
					.next()
					.is_some_and(|name| closed.contains(&name));

				if let Some(snapshot) = state.compiler.snapshot() {
					let mut update = snapshot.into_update(state.rev);

					update.full_assets = true;
					let full = ServerMessage::Update(update);

					server.send(Some(id), &full.to_json());
				}

				if state.diagnostic.is_some() {
					server.send(Some(id), &state.diagnostic_json());
				}
			}
			Event::Left(platform) => eprintln!("Disconnected: {platform}"),
			Event::Message(_, EngineMessage::Reload) => reload(state, server),
			Event::Message(platform, message) => report(&platform, message),
		}
	}

	reopened
}

/// 終了したアプリを調べる。
///
/// `wait` が true なら、相手を残してもう一度開かれるのを待つ。false なら外し、異常終了は覚えておく。
/// 残した相手の後始末（Android の転送など）は、dev を終えるときに行う。
fn reap(
	apps: &mut Vec<Running<'_>>,
	failure: &mut Option<ExitStatus>,
	stop: &AtomicBool,
	wait: bool,
) -> Result<()> {
	let mut index = 0;

	while index < apps.len() {
		let running = &mut apps[index];
		let exited = match &mut running.app {
			Some(app) if !running.closed => match app.exited() {
				Ok(status) => status,
				// Android はプロセスがなくなると理由を返す。待つ場合は終了として扱う。
				Err(error) if wait => {
					eprintln!("{error:#}");
					running.closed = true;
					eprintln!("Open the app again to reconnect (Ctrl+C to quit)");
					None
				}
				Err(error) => return Err(error),
			},
			_ => None,
		};
		let Some(status) = exited else {
			index += 1;
			continue;
		};

		// Ctrl+C はアプリにも届くので、先に終わっていても正常終了にする。
		std::thread::sleep(TICK);

		eprintln!("The app exited");

		if wait {
			if !status.success() && !stop.load(Ordering::SeqCst) {
				eprintln!("The app crashed ({status})");
			}

			apps[index].closed = true;
			eprintln!("Open the app again to reconnect (Ctrl+C to quit)");
			index += 1;
			continue;
		}

		if !status.success() && !stop.load(Ordering::SeqCst) {
			*failure = Some(status);
		}

		apps.remove(index);
	}

	Ok(())
}

/// コンパイラと、Engine に送った更新の番号。
struct State {
	root: PathBuf,
	diagnostic: Option<String>,
	/// 直近に送った CSS のうち、Engine が読めない箇所。
	css_warnings: Vec<crate::styles::CssWarning>,
	compiler: Compiler,
	checker: Checker,
	preserve_state: bool,
	rev: u64,
	/// 今のアプリが使う、ネイティブコードに関わるモジュール。
	native: BTreeSet<String>,
	/// ホストを作り直していない変更があるか。
	native_changed: bool,
	/// ソースの `<WidgetElement>`。種類が変わると、開発用のアプリを作り直す。
	widgets: Vec<WidgetDefinition>,
}

impl State {
	/// 検査と変換を同じプロジェクトのルートで開始する。
	fn new(
		root: &Path,
		source: &Path,
		entry: &str,
		preserve_state: bool,
		settings: AppSettings,
	) -> Self {
		Self {
			root: root.to_owned(),
			diagnostic: None,
			css_warnings: Vec::new(),
			compiler: Compiler::new(root, entry)
				.with_cache(crate::project::compiler_cache(root))
				.with_public_env(settings.public_env)
				.with_allow_http(settings.allow_http),
			preserve_state,
			checker: Checker::new(root, source),
			rev: 0,
			native: BTreeSet::new(),
			native_changed: false,
			widgets: Vec::new(),
		}
	}

	/// 起動する相手ごとに、アプリのネイティブコードを入れたホストを用意する。
	fn develop(&mut self, source: &Path, targets: &[&Target]) -> Result<Vec<PathBuf>> {
		// 失敗した場合も、次に保存するまでは同じコンパイルを繰り返さない。
		self.native_changed = false;

		let mut code = NativeCode::load(&self.root, self.native.iter().map(String::as_str))?;
		let config = crate::config::Config::load(&self.root)?;

		code.widgets = config.all_widgets(&self.widgets)?;
		code.name = config.name;

		targets
			.iter()
			.map(|target| {
				let made = target.driver.develop(source, &target.artifact, &code)?;

				Ok(made.unwrap_or_else(|| target.artifact.clone()))
			})
			.collect()
	}

	/// 変換の結果から、使うネイティブコードの増減を覚える。
	fn track_native(&mut self, update: &Update) {
		for module in &update.modules {
			if native::is_related(&module.id) && self.native.insert(module.id.clone()) {
				self.native_changed = true;
			}
		}

		for id in &update.removed {
			self.native_changed |= self.native.remove(id);
		}
	}

	/// ウィジェットの追加、削除、名前などの変更を覚える。中身の変更は作り直しがいらない。
	fn track_widgets(&mut self, widgets: Vec<WidgetDefinition>) {
		if widgets != self.widgets {
			self.widgets = widgets;
			self.native_changed = true;
		}
	}

	/// 初回に失敗した場合にも、接続してきた端末に診断を送る。
	fn diagnostic_json(&self) -> String {
		ServerMessage::Diagnostic {
			message: self.diagnostic.clone(),
		}
		.to_json()
	}

	/// 変更を変換して、Engine に送る差分があれば返す。
	/// 失敗した変更は、次に成功したときの差分にコンパイラが含める。
	fn compile(&mut self, paths: &[PathBuf]) -> Option<Update> {
		self.diagnostic = None;
		// 補助のファイルは変換に現れないので、使っている間は保存されたパスで判断する。
		self.native_changed |=
			!self.native.is_empty() && paths.iter().any(|path| native::is_source(path));

		let update = match self
			.checker
			.validate(paths)
			.and_then(|pending| self.compiler.apply_changes(&pending))
		{
			Ok(mut set) => {
				// 差分にもウィジェットは全件含まれる。未変更の素材を複製せず、定義だけを移す。
				self.track_widgets(std::mem::take(&mut set.widgets));

				if set.is_empty() {
					self.report_entry();
					return None;
				}

				self.rev += 1;
				let mut update = set.into_update(self.rev);

				self.track_native(&update);

				// CSS を含まない差分では、前回の警告を残す。
				if !update.styles.is_empty() {
					let found = crate::styles::warnings(&self.root, &update.styles);

					// 別の CSS を保存しても、表示済みの警告は繰り返さない。
					for warning in &found {
						if !self.css_warnings.contains(warning) {
							eprintln!("{warning}");
						}
					}

					self.css_warnings = found;
				}

				update.reset_state =
					!self.preserve_state && self.rev > 1 && !update.modules.is_empty();
				Some(update)
			}
			Err(error) => {
				self.diagnostic = Some(crate::diagnostic::describe(&self.root, &error));
				let code = error
					.0
					.first()
					.map(crate::diagnostic::code)
					.unwrap_or_default();

				eprintln!("Transform error {code}:\n{error}");
				None
			}
		};

		self.report_entry();
		update
	}

	/// 変換が成功しても、入口が画面を返さなければ空の画面になるため、端末に知らせる。
	/// 画面を持たないモジュールを入口にした開発も続けられるよう、更新は止めない。
	fn report_entry(&self) {
		if self.diagnostic.is_some() {
			return;
		}

		if let Some(problem) = self.compiler.entry_problem() {
			eprintln!("Warning: {}", ruvo_compiler::Diagnostics(vec![problem]));
		}
	}
}

/// 端末の表示を変える制御文字を、見える形に直す。改行とタブは残す。
///
/// アプリの記録には、通信で受け取った文字も入る。そのまま出すと、画面の消去や、
/// 端末によってはクリップボードの書き換えに使われる。
fn printable(text: &str) -> String {
	let mut output = String::with_capacity(text.len());

	for c in text.chars() {
		if c.is_control() && c != '\n' && c != '\t' {
			output.extend(c.escape_unicode());
		} else {
			output.push(c);
		}
	}

	output
}

/// Engine からの返事を表示する。
fn report(platform: &str, message: EngineMessage) {
	match message {
		EngineMessage::Applied { rev, ms } => {
			eprintln!("#{rev} applied by the engine: {platform} ({ms:.2} ms)")
		}
		EngineMessage::Presented { rev } => {
			eprintln!("#{rev} frame drawn: {platform}")
		}
		EngineMessage::Error(error) => {
			let (place, stack) = (error.place(), error.stack_text());
			let text = format!("{place} {}{stack}", error.message);

			eprintln!("Error ({platform}) {}", printable(&text));
		}
		EngineMessage::Log { level, message } => {
			eprintln!("[{platform}] {}: {}", level.name(), printable(&message));
		}
		EngineMessage::Hello { .. } | EngineMessage::Reload => {}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::fs;

	/// 起動の回数を数え、指定した回だけ失敗する相手。
	struct Fake {
		launches: Arc<std::sync::atomic::AtomicUsize>,
		fail_at: usize,
		/// 開発用の成果物。None は共用のまま。
		made: Arc<std::sync::Mutex<Option<PathBuf>>>,
	}

	/// 終了しないアプリ。
	struct Idle;

	impl App for Idle {
		fn exited(&mut self) -> Result<Option<ExitStatus>> {
			Ok(None)
		}
	}

	impl Driver for Fake {
		fn build(&self, _: &crate::cache::Toolchain) -> Result<crate::cache::Build> {
			bail!("使わない")
		}

		fn collect(&self, _: &Path, _: &Path) -> Result<PathBuf> {
			bail!("使わない")
		}

		fn develop(&self, _: &Path, _: &Path, _: &NativeCode) -> Result<Option<PathBuf>> {
			Ok(self.made.lock().unwrap().clone())
		}

		fn launch(&self, _: &Path, _: &str, _: &str, _: &LaunchOptions) -> Result<Box<dyn App>> {
			if self.launches.fetch_add(1, Ordering::SeqCst) + 1 == self.fail_at {
				bail!("Address already in use");
			}

			Ok(Box::new(Idle))
		}
	}

	/// 成果物が同じなら起動し直さない。失敗しても相手は残り、次の変更で起動する。
	#[test]
	fn restart_relaunches_only_changed_hosts_and_survives_failure() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let launches = Arc::new(std::sync::atomic::AtomicUsize::new(0));
		let made = Arc::new(std::sync::Mutex::new(None));
		let target = Target {
			platform: Platform::Web,
			driver: Box::new(Fake {
				launches: launches.clone(),
				fail_at: 2,
				made: made.clone(),
			}),
			artifact: root.join("shared"),
		};
		let server = Server::start().unwrap();
		let options = LaunchOptions::default();
		let mut state = State::new(root, root, "app.ts", true, Default::default());
		let mut apps = vec![launch(root, &target, &target.artifact, &server, &options).unwrap()];
		let mut save = |apps: &mut Vec<Running<'_>>| {
			state.native_changed = true;
			restart(&mut state, root, &server, &options, apps).unwrap();
		};

		save(&mut apps);
		assert_eq!(launches.load(Ordering::SeqCst), 1);

		*made.lock().unwrap() = Some(root.join("own"));
		save(&mut apps);
		assert_eq!(apps.len(), 1);
		assert!(apps[0].app.is_none());

		save(&mut apps);
		assert!(apps[0].app.is_some());
		assert_eq!(apps[0].artifact, root.join("own"));
		assert_eq!(launches.load(Ordering::SeqCst), 3);

		save(&mut apps);
		assert_eq!(launches.load(Ordering::SeqCst), 3);
	}

	/// キーでの起動し直しは、失敗しても相手を残す。ブラウザは起動し直さない。
	#[test]
	fn relaunch_restarts_apps_but_not_browsers() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let launches = Arc::new(std::sync::atomic::AtomicUsize::new(0));
		let target = |platform| Target {
			platform,
			driver: Box::new(Fake {
				launches: launches.clone(),
				fail_at: 3,
				made: Default::default(),
			}),
			artifact: root.join("shared"),
		};
		let targets = [target(Platform::Ios), target(Platform::Web)];
		let server = Server::start().unwrap();
		let options = LaunchOptions::default();
		let mut apps: Vec<Running<'_>> = targets
			.iter()
			.map(|item| launch(root, item, &item.artifact, &server, &options).unwrap())
			.collect();

		relaunch(root, &server, &options, &mut apps);
		assert_eq!(launches.load(Ordering::SeqCst), 3);
		assert!(apps[0].app.is_none());
		assert!(apps[1].app.is_some());

		relaunch(root, &server, &options, &mut apps);
		assert!(apps[0].app.is_some());
		assert_eq!(launches.load(Ordering::SeqCst), 4);
	}

	/// CSS だけの差分で定義を失わず、定義を削除したときだけネイティブ側の変更を知らせる。
	#[test]
	fn widgets_survive_css_only_changes() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let app = root.join("app.tsx");
		let css = root.join("theme.css");
		let mut state = State::new(root, root, "app.tsx", true, Default::default());

		fs::write(
			&app,
			r#"import './theme.css';
			import { WidgetElement } from "ruvo/widgets";
			export default () => <WidgetElement name="memo" title="メモ" />;"#,
		)
		.unwrap();
		fs::write(&css, "text { color: red; }").unwrap();
		state.compile(&[]).unwrap();
		assert_eq!(state.widgets[0].name, "memo");
		assert!(state.native_changed);
		state.native_changed = false;
		fs::write(&css, "text { color: blue; }").unwrap();
		let update = state.compile(&[css]).unwrap();

		assert!(update.modules.is_empty() && update.assets.is_empty());
		assert_eq!(state.widgets.len(), 1);
		assert!(!state.native_changed);

		// 同じ削除を、保存時の差分と c による全変換の両方に渡す。
		let mut rebuilt = State::new(root, root, "app.tsx", true, Default::default());
		let mut server = Server::start().unwrap();

		rebuilt.compile(&[]).unwrap();
		rebuilt.native_changed = false;
		fs::write(&app, "import './theme.css';export default () => null;").unwrap();
		state.compile(&[app]).unwrap();
		assert!(state.widgets.is_empty() && state.native_changed);
		assert!(recompile(&mut rebuilt, root, "app.tsx", &mut server));
		assert!(rebuilt.widgets.is_empty() && rebuilt.native_changed);
	}

	/// R で Web に送る初期化は、再コンパイルした 1 回だけ。ブラウザの代わりにテスト用の接続を使う。
	#[test]
	fn web_restart_sends_one_snapshot() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let target = Target {
			platform: Platform::Web,
			driver: Box::new(Fake {
				launches: Default::default(),
				fail_at: 0,
				made: Default::default(),
			}),
			artifact: root.join("shared"),
		};
		let mut state = State::new(root, root, "app.ts", true, Default::default());
		let mut server = Server::start().unwrap();
		let options = LaunchOptions::default();
		let mut apps = vec![launch(root, &target, &target.artifact, &server, &options).unwrap()];

		fs::write(
			root.join("app.ts"),
			"export default function App() { return null; }",
		)
		.unwrap();
		state.compile(&[]).unwrap();
		let first = state.rev;
		let (mut client, _) = tungstenite::connect(server.url()).unwrap();
		let tungstenite::stream::MaybeTlsStream::Plain(socket) = client.get_ref() else {
			panic!("テスト用のローカル接続が必要");
		};

		socket
			.set_read_timeout(Some(Duration::from_secs(3)))
			.unwrap();
		client
			.send(tungstenite::Message::text(
				EngineMessage::hello(&server.token, "web").to_json(),
			))
			.unwrap();
		let deadline = Instant::now() + Duration::from_secs(3);
		while !server.has_clients() {
			assert!(Instant::now() < deadline, "テスト用の接続が未完了");
			server.poll();
			std::thread::sleep(Duration::from_millis(2));
		}

		recompile_and_relaunch(&mut state, root, "app.ts", &mut server, &options, &mut apps);
		assert_eq!(state.rev, first + 1);
		let read = |client: &mut tungstenite::WebSocket<_>| {
			ServerMessage::from_json(client.read().unwrap().to_text().unwrap()).unwrap()
		};

		assert!(matches!(
			read(&mut client),
			ServerMessage::Diagnostic { .. }
		));
		let ServerMessage::Update(update) = read(&mut client) else {
			panic!("全件の更新が必要")
		};
		assert!(update.is_snapshot() && update.reset_state);
		assert_eq!(update.rev, state.rev);
	}

	/// 再コンパイルで、外した CSS を端末から消せる。
	#[test]
	fn recompile_reports_removed_styles() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let app = root.join("app.ts");

		fs::write(&app, "import './theme.css';").unwrap();
		fs::write(root.join("theme.css"), "text { color: red; }").unwrap();
		let mut compiler = Compiler::new(root, "app.ts");

		compiler.apply_changes(&[]).unwrap();
		let before = compiler.snapshot().unwrap();

		fs::write(&app, "export const x = 1;").unwrap();
		let after = Compiler::new(root, "app.ts")
			.apply_changes(&[])
			.unwrap()
			.into_update(2);

		assert_eq!(missing_ids(&before, &after), ["theme.css"]);
	}

	/// 改行とタブだけを残し、端末への命令になる文字は見える形にする。
	#[test]
	fn log_keeps_terminal_intact() {
		assert_eq!(printable("一行目\n\t二行目"), "一行目\n\t二行目");
		assert_eq!(
			printable("a\u{1b}]52;c;AA\u{7}\r\u{9b}2J"),
			"a\\u{1b}]52;c;AA\\u{7}\\u{d}\\u{9b}2J"
		);
	}

	/// 同じプロジェクトの別表記でも領域を統一し、別プロジェクトとは区別する。
	#[test]
	fn storage_scope_follows_project_root() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let child = root.join("別の本棚");

		fs::create_dir(&child).unwrap();
		let scope = project_scope(root).unwrap();

		assert_eq!(scope.len(), 64);
		assert_eq!(project_scope(&child.join("..")).unwrap(), scope);
		assert_ne!(project_scope(&child).unwrap(), scope);
	}

	/// 型エラーがあった保存と修正が別ファイルでも、修正後に両方を反映する。
	#[test]
	#[ignore = "Node.js と packages/ruvo の開発依存が必要"]
	fn typed_updates_recover_across_files() {
		let dir = tempfile::tempdir().unwrap();
		let root = dir.path();
		let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
		let config =
			r#"{"compilerOptions":{"target":"es2022","strict":true,"types":[],"lib":["es2022"]}}"#;

		fs::write(root.join("tsconfig.json"), config).unwrap();
		let app = root.join("app.ts");
		let dep = root.join("data.ts");
		let style = root.join("theme.css");

		fs::write(
			&app,
			"import './theme.css'; import { x } from './data'; export const y: number = x;",
		)
		.unwrap();
		fs::write(&dep, "export const x = 42;").unwrap();
		fs::write(&style, "text { color: red; }").unwrap();
		let mut state = State::new(root, &source, "app.ts", true, Default::default());
		let initial = state.compile(&[]).unwrap();
		let last = state.compiler.snapshot();

		fs::write(&dep, "export const x = '文字';").unwrap();
		assert!(state.compile(&[dep]).is_none());
		assert!(state.diagnostic.as_deref().unwrap().contains("TS2322"));
		assert_eq!(state.compiler.snapshot(), last);
		assert_eq!(state.rev, initial.rev);
		fs::write(&style, "text { color: blue; }").unwrap();
		assert!(state.compile(std::slice::from_ref(&style)).is_none());
		fs::write(
			&app,
			"import './theme.css'; import { x } from './data'; export const y: string = x.trim();",
		)
		.unwrap();
		let update = state.compile(&[app]).unwrap();

		assert!(state.diagnostic.is_none());
		assert_eq!(update.rev, initial.rev + 1);
		assert_eq!(update.modules.len(), 2);
		assert_eq!(update.styles.len(), 1);
		assert!(update.styles[0].css.contains("blue"));
		assert!(state.compile(&[]).is_none());
		assert!(state.css_warnings.is_empty());

		// 保存した CSS を Engine が読めないときは、CLI にもファイルと行を知らせる。
		fs::write(&style, "text {\n\tcolumn-count: 2;\n}").unwrap();
		state.compile(&[style]).unwrap();

		assert_eq!(state.css_warnings.len(), 1);
		assert_eq!(state.css_warnings[0].file, "theme.css");
		assert_eq!(state.css_warnings[0].line, 2);
	}
}
