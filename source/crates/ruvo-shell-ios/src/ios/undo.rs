//! OS の取り消しとやり直しを、Engine が持つ入力欄の履歴につなぐ。
//!
//! 主な機能
//! - Command + Z、Shift + Command + Z、3本指の操作、編集メニューの受け取り
//! - 取り消しとやり直しができるかの返答
//!
//! 履歴は Engine だけが持つ。NSUndoManager には何も登録せず、UIKit が呼ぶ入口だけを使う。

use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message, msg_send};
use objc2_foundation::NSUndoManager;
use ruvo_engine::EditCommand;

use super::text_view::TextView;

ruvo_host_apple::guarded_class!(
	/// 編集中の欄の履歴を操作する窓口。
	// SAFETY: 上書きするのは引数のない4つのメソッドで、NSUndoManager の内部の記録に触れない。
	// UIKit はメインスレッドで呼ぶ。Drop はない。
	#[unsafe(super(NSUndoManager))]
	#[thread_kind = MainThreadOnly]
	#[name = "RuvoUndoManager"]
	#[ivars = Weak<TextView>]
	pub struct UndoManager;

	impl UndoManager {
		/// 取り消せるかを返す。
		#[unsafe(method(canUndo))]
		fn can_undo(&self) -> bool {
			self.ivars().load().is_some_and(|view| view.can_undo())
		}

		/// やり直せるかを返す。
		#[unsafe(method(canRedo))]
		fn can_redo(&self) -> bool {
			self.ivars().load().is_some_and(|view| view.can_redo())
		}

		/// 1段取り消す。
		#[unsafe(method(undo))]
		fn undo(&self) {
			self.command(EditCommand::Undo);
		}

		/// 1段やり直す。
		#[unsafe(method(redo))]
		fn redo(&self) {
			self.command(EditCommand::Redo);
		}
	}
);

impl UndoManager {
	/// 作成する。ビューが所有するので、逆向きには弱参照だけを置く。
	pub fn new(view: &TextView) -> Retained<Self> {
		let this = Self::alloc(view.mtm()).set_ivars(Weak::from_retained(&view.retain()));

		// SAFETY: NSUndoManager の init の形と一致する。
		unsafe { msg_send![super(this), init] }
	}

	/// ビューがまだあれば、編集の命令を渡す。
	fn command(&self, command: EditCommand) {
		if let Some(view) = self.ivars().load() {
			view.command(command);
		}
	}
}
