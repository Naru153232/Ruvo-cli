//! 接続と更新の診断を AppKit のラベルで表示する。
//!
//! 主な機能
//! - 接続の状況と、最初の画面を出せない理由の表示
//!
//! - 初回表示後もエラーを上部に出し、直前の画面は残す。

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSTextAlignment, NSTextField};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::view::HostView;

/// 説明の左右の余白と高さ。
const MARGIN: f64 = 24.0;
const HEIGHT: f64 = 106.0;
/// 説明を OS の部品より手前に描く重なりの順。
const FRONT_Z: f64 = 2000.0;

impl HostView {
	/// 接続案内は初回のみ表示する。更新成功時には診断を消す。
	pub fn show_status(&self, message: Option<&str>) {
		if message.is_some() && self.ivars().shown.get() {
			return;
		}

		self.display_message(message);
	}

	/// 最後の正常な画面を残し、その上端に診断を出す。
	pub fn show_error(&self, message: &str) {
		self.display_message(Some(message));
	}

	/// 表示中の案内を差し替え、成功したらラベルを取り外す。
	fn display_message(&self, message: Option<&str>) {
		let Some(message) = message else {
			let shown = self.ivars().status.take();

			if let Some(label) = shown {
				label.removeFromSuperview();

				// 診断の文字を選択していると、入力先もラベルと一緒になくなるので戻す。
				if let Some(window) = self.window() {
					window.makeFirstResponder(Some(self));
				}

				self.refresh_accessibility_children();
			}

			self.ivars().shown.set(true);
			return;
		};
		// ビューの操作で AppKit が呼び返しても重ならないよう、借用を終えてから直す。
		let shown = self.ivars().status.borrow().clone();
		let label = shown.unwrap_or_else(|| self.create_status());

		label.setStringValue(&NSString::from_str(message));
		self.refresh_accessibility_children();
	}

	/// 説明のラベルを作り、控えてから画面に足す。
	fn create_status(&self) -> Retained<NSTextField> {
		let label = NSTextField::wrappingLabelWithString(&NSString::new(), self.mtm());
		let size = self.bounds().size;

		label.setFrame(NSRect::new(
			NSPoint::new(MARGIN, 8.0),
			NSSize::new(
				(size.width - MARGIN * 2.0).max(0.0),
				HEIGHT.min(size.height * 0.2),
			),
		));
		label.setAutoresizingMask(
			NSAutoresizingMaskOptions::ViewWidthSizable
				| NSAutoresizingMaskOptions::ViewHeightSizable
				| NSAutoresizingMaskOptions::ViewMaxYMargin,
		);
		label.setAlignment(NSTextAlignment::Left);
		label.setDrawsBackground(true);
		label.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
		label.setTextColor(Some(&NSColor::labelColor()));
		// 後から足す OS の部品より手前に描く。
		label.setWantsLayer(true);

		if let Some(layer) = label.layer() {
			layer.setZPosition(FRONT_Z);
		}

		self.ivars().status.replace(Some(label.clone()));
		self.addSubview(&label);
		label
	}
}
