//! 履歴がある画面で UIKit の端からのスワイプを有効にする。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, sel};
use objc2_ui_kit::{
	UIGestureRecognizerState, UIRectEdge, UIScreenEdgePanGestureRecognizer as Pan,
	UIUserInterfaceLayoutDirection,
};
use ruvo_platform::{Lifecycle, NodeId};
use ruvo_shell_ios::back::completed;

use super::controller::RootController;

/// 操作中に戻り先が変わったときは古い画面のジェスチャーを中止する。
pub(super) struct Back {
	pan: Retained<Pan>,
	target: Cell<Option<NodeId>>,
}

impl RootController {
	/// 端の選択を取り付け前に済ませる。認識後のタッチは UIKit がキャンセルする。
	fn create_back(&self, edge: UIRectEdge) -> Back {
		// SAFETY: 同じメインスレッドで生存中のコントローラーを非所有のターゲットにする。
		// 登録先ビューと認識器はコントローラーが保持し、引数一個のメソッドを同クラスに定義する。
		let pan = unsafe {
			Pan::initWithTarget_action(Pan::alloc(self.mtm()), Some(self), Some(sel!(ruvoBack:)))
		};

		pan.setEdges(edge);
		pan.setMaximumNumberOfTouches(1);
		pan.setCancelsTouchesInView(true);
		pan.setEnabled(false);
		self.text_view().addGestureRecognizer(&pan);
		Back {
			pan,
			target: Cell::new(None),
		}
	}

	/// 一覧の先頭やルーターを使わないアプリでは、端で始まる通常の操作を妨げない。
	pub(super) fn sync_back(&self, target: Option<NodeId>) {
		let back = &self.ivars().back;

		if target.is_none() && back.get().is_none() {
			return;
		}

		let rtl = self.text_view().effectiveUserInterfaceLayoutDirection()
			== UIUserInterfaceLayoutDirection::RightToLeft;
		let edge = if rtl {
			UIRectEdge::Right
		} else {
			UIRectEdge::Left
		};
		let back = back.get_or_init(|| self.create_back(edge));

		if back.target.get() != target || back.pan.edges() != edge {
			back.target.set(None);
			back.pan.setEnabled(false);

			if back.pan.edges() != edge {
				let view = self.text_view();

				view.removeGestureRecognizer(&back.pan);
				back.pan.setEdges(edge);
				view.addGestureRecognizer(&back.pan);
			}

			back.target.set(target);
			back.pan.setEnabled(target.is_some());
		}
	}

	/// 操作完了時だけ Android と同じキーを一組送る。キーの既定動作はアプリが止められる。
	pub(super) fn finish_back(&self, pan: &Pan) {
		if pan.state() != UIGestureRecognizerState::Ended
			|| self.ivars().lifecycle.get() != Lifecycle::Active
		{
			return;
		}

		let Some(target) = self.ivars().back.get().and_then(|back| back.target.get()) else {
			return;
		};
		let view = self.text_view();
		let delta = pan.translationInView(Some(view));
		let velocity = pan.velocityInView(Some(view));
		let width = view.bounds().size.width;

		if !completed(
			width,
			pan.edges() == UIRectEdge::Right,
			delta.x,
			delta.y,
			velocity.x,
		) {
			return;
		}

		self.drive(move |host| {
			if host.engine.back_target() == Some(target) {
				host.engine.go_back();
			}
		});
	}
}
