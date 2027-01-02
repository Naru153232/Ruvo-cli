//! 配布版の起動のうち、画面を待たずに始められる処理を、別のスレッドで先に進める。
//!
//! 主な機能
//! - アプリの JS の評価と、OS のフォントの検索を同時に進める処理
//! - 先に済ませた結果の受け渡しと、間に合わないときのその場での読み込み
//!
//! Activity が画面を組み立てている間に [`begin`] で始め、大きさが決まったら [`take`] で受け取る。

use std::sync::{Mutex, PoisonError};
use std::thread::{Builder, JoinHandle};

use ruvo_engine::read_resources;
use ruvo_js_quickjs::{Limits, PreparedEngine, QuickJsEngine};
use ruvo_platform::{JsEngine, ScriptError};
use ruvo_protocol::Resources;
use ruvo_text_parley::SystemFonts;

/// 評価するスクリプトの名前。例外の位置に出る。
const SCRIPT: &str = "application.js";

/// 進めている準備。使うのは次に作る画面だけなので、一つだけ持つ。
static CURRENT: Mutex<Option<Startup>> = Mutex::new(None);

/// 別のスレッドで進んでいる準備。
struct Startup {
	js: JoinHandle<Result<PreparedEngine, ScriptError>>,
	fonts: JoinHandle<SystemFonts>,
	resources: Resources,
}

/// Engine を作る材料。
pub struct Parts {
	pub js: QuickJsEngine,
	pub fonts: SystemFonts,
	pub resources: Resources,
}

impl Parts {
	/// 呼び出したスレッドで、すべてを順に用意する。
	pub fn read(script: &str, resources: &[u8]) -> Result<Self, ScriptError> {
		Self::read_with_limits(script, resources, Limits::packaged())
	}

	/// 別スレッドでの準備ができなくても、同じ端末向けの上限を使う。
	pub(crate) fn read_with_limits(
		script: &str,
		resources: &[u8],
		limits: Limits,
	) -> Result<Self, ScriptError> {
		let resources = read_resources(resources)?;
		let mut js = QuickJsEngine::with_limits(limits)?;

		js.eval(SCRIPT, script)?;
		Ok(Self {
			js,
			fonts: SystemFonts::load(),
			resources,
		})
	}
}

/// 準備を始める。始められないか素材が壊れていれば何も残さず、[`Parts::read`] に理由を任せる。
pub fn begin(script: String, resources: &[u8]) {
	begin_with_limits(script, resources, Limits::packaged());
}

/// 配布版の事前評価の時点から、端末に合わせた上限を適用する。
pub(crate) fn begin_with_limits(script: String, resources: &[u8], limits: Limits) {
	let fonts = Builder::new()
		.name("ruvo-fonts".to_owned())
		.spawn(SystemFonts::load);
	let js = ruvo_js_quickjs::prepare_with_limits(SCRIPT, script, limits);
	let resources = read_resources(resources);

	if let (Ok(fonts), Ok(js), Ok(resources)) = (fonts, js, resources) {
		let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);

		*current = Some(Startup {
			js,
			fonts,
			resources,
		});
	}
}

/// 準備が終わるのを待って受け取る。始めていないか失敗していれば `None`。
pub fn take() -> Option<Parts> {
	let startup = CURRENT
		.lock()
		.unwrap_or_else(PoisonError::into_inner)
		.take()?;
	let js = startup.js.join().ok()?.ok()?.into_engine();
	let fonts = startup.fonts.join().ok()?;

	Some(Parts {
		js,
		fonts,
		resources: startup.resources,
	})
}
