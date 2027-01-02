//! Ruvo プロジェクトを Engine が実行するモジュールとスタイルに変換し、
//! 以後はファイル変更で変わった分だけを返す。
//!
//! ```no_run
//! # use ruvo_compiler::Compiler;
//! let mut compiler = Compiler::new("my-app", "src/App.tsx");
//! let everything = compiler.build_all()?;
//! let changes = compiler.apply_changes(&["src/App.tsx".into()])?;
//! # Ok::<(), ruvo_compiler::Diagnostics>(())
//! ```

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod app_info;
mod assets;
mod audit;
mod barrel;
mod builtins;
mod cache;
mod captures;
mod commonjs;
mod config;
mod css_import;
mod css_modules;
mod css_url;
mod diagnostics;
mod entry;
mod environment;
mod expressions;
mod globals;
mod images;
mod json;
mod keys;
mod module;
mod native_code;
mod package;
mod packages;
mod parallel;
mod public_env;
mod references;
mod release;
mod resolve;
mod script;
mod sdk;
mod stable;
mod style;
mod trace;
mod types;
mod ui;
mod update;
mod web_host;
mod widgets;

use css_import::Wrap;
use update::State;

pub use audit::PackageReport;
pub use cache::{CacheStats, DEFAULT_CACHE_LIMIT};
pub use config::{CONFIG_FILE, MAX_CONFIG_BYTES, migrate_config, parse_config};
pub use native_code::{
	NativeField, NativeFunction, NativeLanguage, NativeParameter, NativeShape, NativeSource,
	NativeType, NativeUnit, native_files, native_headers, native_jars, write_native_types,
};
pub use package::compact;
pub use public_env::{PUBLIC_PREFIX, PublicEnv, check_public_name, check_secret_name};
pub use ruvo_protocol::{Asset, Module, Style};
pub use sdk::SDK_SOURCES;
pub use types::*;
pub use ui::{Component, ComponentUse, UiCounts, UiReport};
pub use web_host::compact_web_host;
pub use widgets::WidgetDefinition;

pub struct Compiler {
	root: PathBuf,
	entry: String,
	scripts: HashMap<String, script::Script>,
	styles: HashMap<String, Sheet>,
	/// 送信済みの状態と中身を共有し、未変更の素材を保存のたびに複製しない。
	assets: HashMap<String, Arc<Asset>>,
	/// 変換結果のディスク上の保存先。指定しなければ保存しない。
	cache: Option<cache::Store>,
	/// 全変換で使うスレッドの上限。None なら CPU の数に合わせる。
	threads: Option<usize>,
	/// `import.meta.env` で読める公開設定。
	public_env: PublicEnv,
	/// 暗号化しない通信を許すか。変換には使わず、返す内容に写す。
	allow_http: bool,
	/// 最後に成功した呼び出しで返した内容。
	sent: Option<State>,
}

impl Compiler {
	/// `root` はプロジェクトのディレクトリ、`entry` は `root` から見たアプリの開始モジュール。
	pub fn new(root: impl AsRef<Path>, entry: &str) -> Self {
		let root = root.as_ref();

		Compiler {
			root: root.canonicalize().unwrap_or_else(|_| root.to_path_buf()),
			entry: entry.trim_start_matches("./").to_string(),
			scripts: HashMap::new(),
			styles: HashMap::new(),
			assets: HashMap::new(),
			cache: None,
			threads: None,
			public_env: PublicEnv::new(),
			allow_http: false,
			sent: None,
		}
	}

	/// アプリのコードが `import.meta.env` で読める公開設定を指定する。
	pub fn with_public_env(mut self, public_env: PublicEnv) -> Self {
		if self.public_env != public_env {
			// 保存先と同じく、以前の公開値を埋め込んだ変換結果だけを破棄する。
			self.scripts.retain(|_, script| !script.uses_public_env);
			self.public_env = public_env;
		}

		self
	}

	/// 設定の `allowHttp` を指定する。
	pub fn with_allow_http(mut self, allow_http: bool) -> Self {
		self.allow_http = allow_http;
		self
	}

	/// プロジェクト全体を最初から変換して全件を返す。
	pub fn build_all(&mut self) -> Result<UpdateSet, Diagnostics> {
		self.scripts.clear();
		self.styles.clear();
		self.assets.clear();
		let sources = barrel::Sources::new(&self.root);

		self.prefetch(&sources);
		let state = self.collect(sources)?;

		self.sent = Some(state);

		if let Some(cache) = &self.cache {
			cache.prune();
		}

		Ok(self.snapshot().expect("just stored"))
	}

	/// `paths`(絶対パスか root 相対)の影響分を再変換し、前回成功時との差だけを返す。
	///
	/// エラーのときは何も送ったことにせず、次に成功した呼び出しに変更が含まれる。
	pub fn apply_changes(&mut self, paths: &[PathBuf]) -> Result<UpdateSet, Diagnostics> {
		if self.sent.is_none() {
			return self.build_all();
		}

		self.invalidate(paths);

		let state = self.collect(barrel::Sources::new(&self.root))?;
		let before = self.sent.take().unwrap_or_default();
		let update = UpdateSet {
			allow_http: self.allow_http,
			..update::between(&self.entry, &before, &state)
		};

		self.sent = Some(state);
		Ok(update)
	}

	/// 変更されたパスに当たるキャッシュを捨てる。別名の symlink でも実体で比べる。
	/// パスは名前変更や削除されたディレクトリのこともある。
	fn invalidate(&mut self, paths: &[PathBuf]) {
		let root = &self.root;
		let real = |path: &Path| resolve::real_path(root, path);
		let changed: Vec<PathBuf> = paths.iter().filter_map(|path| real(path)).collect();
		let fresh = |id: &String| {
			let here = real(Path::new(resolve::file_of(id)));

			!here.is_some_and(|here| changed.iter().any(|path| here.starts_with(path)))
		};

		// ネイティブコードは同じ名前の別の言語のファイルもまとめて読むので、一緒に捨てる。
		let native = paths.iter().any(|path| NativeLanguage::of(path).is_some());

		self.scripts
			.retain(|id, _| fresh(id) && !(native && native_code::is_native(id)));
		self.styles.retain(|id, _| fresh(id));
		self.assets.retain(|id, _| fresh(id));
	}

	/// 直前に成功した変換の JSX 集計。型消去や関数への変換を行う前に解析する。
	pub fn ui_summary(&self) -> Option<&UiReport> {
		self.sent.as_ref().map(|state| &state.ui)
	}

	/// 到達したソース内で確認が必要な部品を、ファイル名と位置の順で返す。
	pub fn component_uses(&self) -> impl Iterator<Item = (&str, &ComponentUse)> {
		self.sent
			.iter()
			.flat_map(|state| state.ui.keys())
			.filter_map(|id| Some((id.as_str(), self.scripts.get(id)?.ui.as_ref()?)))
			.flat_map(|(id, ui)| ui.components.iter().map(move |item| (id, item)))
	}

	/// 直前に成功した変換でアプリに入る npm パッケージの、確認が必要な処理を返す。
	pub fn package_report(&self) -> Vec<PackageReport> {
		let modules = self.sent.iter().flat_map(|state| &state.modules);

		audit::inspect(&self.root, modules.map(|module| module.id.as_str()))
	}

	/// (再)接続した Engine に送る、最後に成功した内容の全件。
	pub fn snapshot(&self) -> Option<UpdateSet> {
		self.sent.as_ref().map(|state| UpdateSet {
			entry: self.entry.clone(),
			modules: state.all_modules().cloned().collect(),
			styles: state.styles.clone(),
			assets: state.assets.iter().map(|asset| (**asset).clone()).collect(),
			removed: Vec::new(),
			allow_http: self.allow_http,
			widgets: state.widgets.clone(),
		})
	}

	/// entry から import をたどり、キャッシュにないものを変換する。
	fn collect(&mut self, sources: barrel::Sources) -> Result<State, Diagnostics> {
		let mut walk = Walk {
			sources,
			state: State::default(),
			seen: HashSet::new(),
			files: HashSet::new(),
			errors: Vec::new(),
		};
		let entry = self.entry.clone();

		if !resolve::is_script(&entry) {
			walk.errors.push(diagnostics::whole_file(
				&entry,
				"The entry must be a .ts / .tsx / .js / .jsx file",
			));
		} else if self.root.join(&entry).is_file() {
			self.visit(&entry, &mut walk);
		} else {
			walk.errors.push(diagnostics::whole_file(
				&entry,
				"the entry file does not exist",
			));
		}

		self.visit_fonts(&mut walk);

		// 到達できなくなった依存をキャッシュから除く。
		self.scripts.retain(|id, _| walk.seen.contains(id));
		self.styles.retain(|id, _| walk.files.contains(id));
		self.assets.retain(|id, _| walk.seen.contains(id));

		if walk.errors.is_empty() {
			Ok(walk.state)
		} else {
			Err(Diagnostics(walk.errors))
		}
	}

	/// `fonts/` に置いたフォントは、import しなくてもアプリに入れる。
	fn visit_fonts(&mut self, walk: &mut Walk) {
		for id in assets::fonts(&self.root) {
			if !walk.seen.insert(id.clone()) {
				continue;
			}

			if !assets::is_font(&id) {
				let message = "Web fonts (WOFF) are not supported. Use a TTF, OTF or TTC file";

				walk.errors.push(diagnostics::whole_file(&id, message));
				continue;
			}

			let asset = resolve::local_file(&self.root, &id)
				.map_err(|reason| diagnostics::whole_file(&id, reason))
				.and_then(|_| self.asset(&id));

			match asset {
				Ok(asset) => walk.state.assets.push(asset),
				Err(error) => walk.errors.push(error),
			}
		}
	}

	/// id のモジュールと、その import 先を順に集める。
	fn visit(&mut self, id: &str, walk: &mut Walk) {
		if !walk.seen.insert(id.to_string()) {
			return;
		}

		// アプリの名前とアイコンは、SDK の既定値をプロジェクトの設定に差し替える。
		if id == app_info::ID {
			self.app_info(walk);
			return;
		}

		if let Some(embedded) = sdk::lookup(id) {
			match embedded {
				Ok(source) => {
					for import in &source.imports {
						self.visit(&import.id, walk);
					}

					walk.state.sdk.push(&source.module);
				}
				Err(errors) => walk.errors.extend_from_slice(&errors.0),
			}

			return;
		}

		if let Err(reason) = resolve::local_file(&self.root, id) {
			self.scripts.remove(id);
			self.styles.remove(id);
			self.assets.remove(id);
			walk.errors.push(diagnostics::whole_file(id, reason));
			return;
		}

		if resolve::is_css(id) {
			self.visit_style(id, &Wrap::default(), walk);
			return;
		}

		if assets::is_asset(id) {
			match self.asset(id) {
				Ok(asset) => walk.asset(asset),
				Err(error) => walk.errors.push(error),
			}

			return;
		}

		if let Err(errors) = self.prepare_script(&walk.sources, id) {
			return walk.errors.extend(errors);
		}

		let imports: Vec<String> = self.scripts[id]
			.imports
			.iter()
			.map(|i| i.id.clone())
			.collect();

		for import in &imports {
			self.visit(import, walk);
		}

		// 依存先を先に登録する。import() の対象は実行時に呼び出した時点で評価する。
		let script = &self.scripts[id];

		if let Some(ui) = &script.ui {
			walk.state.ui.insert(id.to_string(), ui.counts);
		}

		walk.state.widgets.extend_from_slice(&script.widgets);

		walk.state.modules.push(Module {
			id: id.to_string(),
			code: script.code.clone(),
			map: script.map.clone(),
		});
	}

	/// CSS と、その `@import` 先を順に集める。`wrap` は、外側の `@import` に書いた条件。
	fn visit_style(&mut self, id: &str, wrap: &Wrap, walk: &mut Walk) {
		let mut sheet = match self.style(id) {
			Ok(sheet) => sheet,
			Err(error) => return walk.errors.push(error),
		};

		walk.files.insert(id.to_string());
		self.visit_imports(id, &sheet, wrap, walk);
		self.link_urls(id, &mut sheet, walk);

		let variants = self.platform_styles(id, &mut sheet, wrap, walk);

		// 対応表は、TypeScript から import したときに、条件のない CSS と一緒に作る。
		if !wrap.is_empty() {
			sheet.names = None;
			sheet.css = wrap.apply(&sheet.css);
		}

		walk.style(&wrap.id(id), sheet);
		walk.state.styles.extend(variants);
	}

	/// 参照先を先に並べて、import 元の指定が後に勝つようにする。
	fn visit_imports(&mut self, id: &str, sheet: &Sheet, wrap: &Wrap, walk: &mut Walk) {
		if !sheet.layers.is_empty() {
			walk.state.styles.push(Style {
				id: format!("{}#layers", wrap.id(id)),
				css: wrap.apply(&sheet.layers),
			});
		}

		for import in &sheet.imports {
			let target = css_import::target(&self.root, id, import);
			let inner = css_import::wrap(id, import);

			match (target, inner) {
				(Ok(target), Ok(inner)) => {
					let inner = wrap.then(&inner);

					if inner.is_empty() {
						self.visit(&target, walk);
					} else if walk.seen.insert(inner.id(&target)) {
						self.visit_style(&target, &inner, walk);
					}
				}
				(Err(message), _) | (_, Err(message)) => {
					walk.errors.push(sheet.error(id, import, message));
				}
			}
		}
	}

	/// `url()` の素材を先に送り、CSS の指定を素材の id に置き換える。
	fn link_urls(&mut self, id: &str, sheet: &mut Sheet, walk: &mut Walk) {
		if sheet.urls.is_empty() {
			return;
		}

		let mut targets = Vec::new();

		for url in &sheet.urls {
			match css_url::target(&self.root, id, &url.specifier) {
				Ok(target) => {
					self.visit(&target, walk);
					targets.push(target);
				}
				Err(message) => walk
					.errors
					.push(diagnostics::at(id, &sheet.css, url.start, message)),
			}
		}

		if targets.len() == sheet.urls.len() {
			sheet.css = css_url::replace(&sheet.css, &sheet.urls, &targets);
		}
	}

	/// `base` の隣にある端末別の CSS を読み、その端末だけに当たる条件で囲んで返す。
	/// CSS Modules では、別版だけにあるクラス名も `base` の対応表に加える。
	///
	/// 別版の `@import` 先は、共通の CSS より前に並ぶ。
	fn platform_styles(
		&mut self,
		id: &str,
		base: &mut Sheet,
		wrap: &Wrap,
		walk: &mut Walk,
	) -> Vec<Style> {
		let mut styles = Vec::new();

		for platform in css_modules::PLATFORMS {
			let variant = css_modules::variant(id, platform);

			if !self.root.join(&variant).is_file() || !walk.seen.insert(wrap.id(&variant)) {
				continue;
			}

			if let Err(reason) = resolve::local_file(&self.root, &variant) {
				walk.errors.push(diagnostics::whole_file(&variant, reason));
				continue;
			}

			let mut sheet = match self.style(&variant) {
				Ok(sheet) => sheet,
				Err(error) => {
					walk.errors.push(error);
					continue;
				}
			};

			let inner = wrap.then(&Wrap::platform(platform));

			walk.files.insert(variant.clone());
			self.visit_imports(&variant, &sheet, &inner, walk);
			self.link_urls(&variant, &mut sheet, walk);

			if let (Some(names), Some(more)) = (&mut base.names, sheet.names) {
				for name in more {
					if !names.contains(&name) {
						names.push(name);
					}
				}
			}

			styles.push(Style {
				css: inner.apply(&sheet.css),
				id: wrap.id(&variant),
			});
		}

		styles
	}

	/// 画像やフォントを読んでキャッシュする。
	fn asset(&mut self, id: &str) -> Result<Arc<Asset>, Diagnostic> {
		if let Some(asset) = self.assets.get(id) {
			return Ok(asset.clone());
		}

		let asset = Arc::new(assets::read(&self.root, id)?);

		self.assets.insert(id.to_string(), asset.clone());
		Ok(asset)
	}

	/// CSS を読み、検査してキャッシュする。
	fn style(&mut self, id: &str) -> Result<Sheet, Diagnostic> {
		if let Some(sheet) = self.styles.get(id) {
			return Ok(sheet.clone());
		}

		let sheet = load_sheet(&self.root, id)?;

		self.styles.insert(id.to_string(), sheet.clone());
		Ok(sheet)
	}
}

/// CSS を読んで検査する。共有する状態を書き換えないので、複数のスレッドから同時に呼べる。
fn load_sheet(root: &Path, id: &str) -> Result<Sheet, Diagnostic> {
	let source = read(root, id)?;
	let (css, imports, layers) = css_import::extract(&source);

	style::check(id, &css)?;

	let (css, names) = if css_modules::is_css_module(id) {
		let (css, names) = css_modules::scope(id, &css);

		(css, Some(names))
	} else {
		(css, None)
	};

	let urls = css_url::find(&css);

	Ok(Sheet {
		css,
		urls,
		names,
		source: if imports.is_empty() {
			String::new()
		} else {
			source
		},
		imports,
		layers,
	})
}

/// 読み込んだスタイルシート。
#[derive(Clone)]
struct Sheet {
	css: String,
	/// プロジェクト内のファイルを指す `url()`。位置は `css` の中のもの。
	urls: Vec<css_url::CssUrl>,
	/// CSS Modules のときの、クラス名の一覧。
	names: Option<Vec<String>>,
	imports: Vec<css_import::CssImport>,
	/// `@import` より前に書いた、レイヤーの順番の指定。
	layers: String,
	/// `@import` の位置を診断で示すための元のソース。`@import` がなければ空。
	source: String,
}

impl Sheet {
	/// `@import` を書いた場所を指す診断。
	fn error(&self, id: &str, import: &css_import::CssImport, message: String) -> Diagnostic {
		diagnostics::at(id, &self.source, import.offset, message)
	}
}

struct Walk {
	sources: barrel::Sources,
	state: State,
	seen: HashSet<String>,
	/// 読んだ CSS のファイル。条件を付けて読み込んだものも含む。
	files: HashSet<String>,
	errors: Vec<Diagnostic>,
}

impl Walk {
	/// asset と、その id を表すモジュールを加える。
	fn asset(&mut self, asset: Arc<Asset>) {
		let script = assets::script(&asset.id);

		self.state.modules.push(Module {
			id: asset.id.clone(),
			code: script.code,
			map: script.map,
		});
		self.state.assets.push(asset);
	}

	/// スタイルを加える。CSS Modules なら対応表のモジュールも加える。
	fn style(&mut self, id: &str, sheet: Sheet) {
		let id = id.to_string();

		if let Some(names) = sheet.names {
			self.state.modules.push(Module {
				id: id.clone(),
				code: css_modules::exports(&id, &names),
				map: None,
			});
		}

		self.state.styles.push(Style { id, css: sheet.css });
	}
}

/// プロジェクト内のファイルを読む。
fn read(root: &Path, id: &str) -> Result<String, Diagnostic> {
	let path =
		resolve::local_file(root, id).map_err(|reason| diagnostics::whole_file(id, reason))?;

	fs::read_to_string(path).map_err(|e| diagnostics::whole_file(id, format!("cannot read: {e}")))
}
