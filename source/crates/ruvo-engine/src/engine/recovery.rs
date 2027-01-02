//! JS が上限を超えて止まったときの後始末と、新しい環境への引き継ぎ。
//!
//! 主な機能
//! - 応答を受け取れなくなった OS への依頼の中止と、前の画面の維持
//! - 開発版の次の更新での復旧と、配布版の自動の起動し直し
//! - 新しい画面が前の要素や依頼の番号を引き継がないための入れ替え

use std::collections::BTreeSet;

use ruvo_platform::{
	JsEngine, LogLevel, Platform, ScreenOptions, ScriptError, TextSystem, Time, WindowOptions, msg,
};
use serde_json::Value;

use super::Engine;
use crate::dialog::DIAGNOSTIC_ID;
use crate::script;

/// 同梱したスクリプトの名前。例外の位置に出る。
pub(super) const PACKAGED_SCRIPT: &str = "application.js";

/// 起動し直してからこの時間より早く止まったら、同じ原因とみなして繰り返さない。
const RETRY_AFTER: Time = 60_000.0;

/// 同梱したスクリプトを読む処理。中身を動作中ずっと持ち続けないよう、必要になってから呼ぶ。
type Source = Box<dyn Fn() -> Result<String, ScriptError>>;

/// JS の環境を作り直すために、環境の外で覚えておくもの。
#[derive(Default)]
pub(super) struct Recovery {
	/// 後始末を終え、新しい環境の用意を待っているか。
	stopped: bool,
	/// 止まった環境の要素が画面に残っているか。
	old_tree: bool,
	/// SDK が付けた最後の番号。前の環境への遅い応答を、新しい依頼の結果と取り違えない。
	device_id: u64,
	dialog_id: u64,
	media_id: u64,
	/// 答えを待っている OS の警告やメニュー。
	dialogs: BTreeSet<u32>,
	/// アプリがホストの既定値から変えた設定。
	screen: bool,
	window: bool,
	menu: bool,
	/// 配布版だけが持つ。
	source: Option<Source>,
	/// 起動し直す時刻と、前に起動し直した時刻。
	restart_at: Option<Time>,
	restarted: Option<Time>,
}

impl Recovery {
	/// 依頼に使った番号を覚える。SDK は種類ごとに 1 から順に付ける。
	pub(super) fn note_request(&mut self, kind: &str, id: u64) {
		if id > (1 << 53) - 1 {
			return;
		}

		let last = match kind {
			"dialog" if id >= u64::from(DIAGNOSTIC_ID) => return,
			"dialog" => &mut self.dialog_id,
			"media" => &mut self.media_id,
			_ => &mut self.device_id,
		};

		*last = (*last).max(id);
	}

	/// 新しい環境は、ホストの設定が既定値だという前提で始まる。変えた種類だけを覚える。
	pub(super) fn note_setting(&mut self, kind: &str) {
		match kind {
			"screen" => self.screen = true,
			"window" => self.window = true,
			"menu" => self.menu = true,
			_ => {}
		}
	}

	/// 開いた OS の表示を覚える。
	pub(super) fn open_dialog(&mut self, id: u32) {
		self.dialogs.insert(id);
	}

	/// 答えが届いたか、アプリが閉じた表示を忘れる。
	pub(super) fn close_dialog(&mut self, id: u32) {
		self.dialogs.remove(&id);
	}

	/// 起動し直すために起こしてもらう時刻。
	pub(super) fn next_wake(&self) -> Option<Time> {
		self.restart_at
	}

	/// 前に起動し直したばかりでなければ、起動し直しを予約する。
	fn schedule(&mut self, now: Time) {
		let early = (self.restarted).is_some_and(|last| now - last < RETRY_AFTER);

		if self.stopped && self.source.is_some() && !early {
			self.restart_at = Some(now);
		}
	}
}

/// 新しい画面の要素を作る命令か。作る命令なしに、ほかの命令だけが届くことはない。
fn creates_element(op: &[Value]) -> bool {
	matches!(
		op.first().and_then(Value::as_str),
		Some("create" | "text" | "root")
	)
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 配布版のホストが、起動の直後に一度呼ぶ。`load` は同梱した `application.js` を返す。
	///
	/// JS が上限を超えて止まると、Engine は次の [`Event::Wake`](ruvo_platform::Event::Wake) で
	/// これを呼び、アプリを最初から起動し直す。開発版では呼ばず、次の更新で復旧する。
	pub fn set_restart_source(
		&mut self,
		load: impl Fn() -> Result<String, ScriptError> + 'static,
	) {
		self.recovery.source = Some(Box::new(load));
	}

	/// 利用者が OS の表示に答えたので、止まったときに閉じる対象から外す。
	pub(crate) fn dialog_answered(&mut self, id: u32) {
		self.recovery.close_dialog(id);
	}

	/// 止まった JS を待つものを片付ける。画面は次の環境が描くまで残す。
	///
	/// イベントの途中でも呼ばれるので、入力と要素には触れない。続けて呼んでもよい。
	pub(super) fn stop_script(&mut self) {
		(self.js_wake, self.js_frame) = (None, false);

		if std::mem::replace(&mut self.recovery.stopped, true) {
			return;
		}

		self.recovery.old_tree |= !self.tree.nodes.is_empty();
		// 止まる前に頼まれた操作は、相手の要素がそろっていないことがある。
		self.commands.clear();

		// 受け取った保存の依頼は取り消さず、利用者のデータを最後まで書く。
		self.location.stop(&mut self.platform);
		self.camera.stop(&mut self.platform);
		self.notifications.stop(&mut self.platform);
		self.services.stop(&mut self.platform);
		self.media.stop(&mut self.platform);
		self.drop_closed_overlays();

		for id in std::mem::take(&mut self.recovery.dialogs) {
			self.platform.close_dialog(id);
		}

		let now = self.platform.now();

		self.recovery.schedule(now);
	}

	/// 止まっていれば、開発用の土台から環境を作り直す。動いていれば何もしない。
	pub(super) fn resume_script(&mut self) -> Result<(), ScriptError> {
		if self.js.needs_restart() {
			self.stop_script();
		}

		if !self.recovery.stopped {
			return Ok(());
		}

		script::start(&mut self.js)?;
		self.finish_resume()
	}

	/// 土台の評価の後に、起動時と同じ値と、前の環境から続ける番号を渡す。
	fn finish_resume(&mut self) -> Result<(), ScriptError> {
		let Recovery {
			device_id,
			dialog_id,
			media_id,
			..
		} = self.recovery;
		let source = format!(
			"Object.assign(globalThis.__ruvo, \
			 {{ deviceId: {device_id}, dialogId: {dialog_id}, mediaId: {media_id} }});"
		);

		self.js.eval("ruvo:bootstrap", &source)?;
		self.reset_settings();
		Self::configure_script(self);

		if self.js.needs_restart() {
			return Err(ScriptError {
				message: msg!("js.stopped").to_owned(),
				..ScriptError::default()
			});
		}

		self.recovery.stopped = false;
		self.recovery.restart_at = None;
		Ok(())
	}

	/// SDK は変わった設定だけを送るので、前の環境が変えたものを既定値に戻しておく。
	fn reset_settings(&mut self) {
		if std::mem::take(&mut self.recovery.screen) {
			self.platform.set_screen(ScreenOptions::default());
		}

		if std::mem::take(&mut self.recovery.window) {
			self.platform.set_window(WindowOptions::default());
		}

		if std::mem::take(&mut self.recovery.menu) {
			self.platform.set_menu(Vec::new());
		}
	}

	/// 前面に戻ったら、止まったままの配布版をもう一度だけ試す。
	pub(super) fn retry_restart(&mut self) {
		let now = self.platform.now();

		self.recovery.restarted = None;
		self.recovery.schedule(now);
	}

	/// 予約した時刻になっていれば、同梱したアプリを最初から起動し直す。
	pub(super) fn restart_if_due(&mut self, now: Time) {
		if self.recovery.restart_at.is_none_or(|at| at > now) {
			return;
		}

		self.recovery.restart_at = None;
		let Some(source) = self.recovery.source.take() else {
			return;
		};

		self.recovery.restarted = Some(now);
		let result = self.restart_package(&source);

		// 途中まで評価した環境に、もう一度同じコードを読ませても起動できない。
		if result.is_ok() || self.js.needs_restart() {
			self.recovery.source = Some(source);
		}

		if matches!(result, Ok(true)) {
			self.replace_stopped_tree();
			self.log(LogLevel::Warn, "Restarted the app after JavaScript stopped");
		}

		if let Err(error) = &result {
			self.report(error, None);
		}

		self.collect_and_report(false);
	}

	/// 起動時と同じ順に評価する。アプリの例外で始められなければ `false`。
	fn restart_package(&mut self, source: &Source) -> Result<bool, ScriptError> {
		let script = source()?;

		self.js.eval(PACKAGED_SCRIPT, &script)?;
		drop(script);
		script::prepare(&mut self.js)?;
		self.finish_resume()?;
		Ok(self.js.call("start", "")? == "true")
	}

	/// 新しい環境が要素を作り始めたら、番号が重なる前に古い要素を外す。
	pub(super) fn prepare_tree(&mut self, ops: &[Vec<Value>]) {
		if self.recovery.old_tree && ops.iter().any(|op| creates_element(op)) {
			self.replace_stopped_tree();
		}
	}

	/// 止まった環境の要素と、それを指す状態をすべて外す。新しい JS には何も知らせない。
	pub(super) fn replace_stopped_tree(&mut self) {
		if !std::mem::take(&mut self.recovery.old_tree) {
			return;
		}

		let roots: Vec<_> = (self.tree.nodes.iter())
			.filter(|(_, node)| node.parent.is_none())
			.map(|(id, _)| *id)
			.collect();

		// 画像の番号は、次の `settle` でホストに返す。
		for id in roots {
			self.tree.remove(id);
		}

		self.tree.interaction = Default::default();
		self.tree.focus_return = None;
		self.tree.transition = None;
		self.tree.restyle.clear();
		self.tree.reordering.clear();
		self.tree.rows.clear();
		self.tree.layer_order.clear();
		self.tree.needs_layout = true;
		self.tree.visual_only = false;

		// 同じ番号の新しい欄に、前の欄の編集を続けさせない。
		self.platform.set_text_input(None);
		self.input.reset();
		self.measures = Default::default();
		self.image_results.clear();
		self.commands.clear();
		self.modal_stack.clear();
		self.camera.forget();
		self.covered.clear();
		self.semantics_focus = None;
		self.release_layer();

		// 番号も中身も同じ表示が続くと、ホストは前の部品を使い回してしまう。
		if !self.overlays.is_empty() {
			self.overlays.clear();
			self.platform.set_overlays(&[]);
		}

		self.dirty = true;
	}
}
