//! 画面の状態を UIKit から集め、Engine に渡す。
//!
//! 主な機能
//! - 大きさ、倍率、セーフエリア、キーボード、配色の取得
//! - 変わったときだけの通知
//! - 最初の大きさが決まったときの Engine の起動

use objc2::runtime::AnyObject;
use objc2::{DefinedClass, sel};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSValue};
use objc2_ui_kit::{
	NSValueUIGeometryExtensions, UIAccessibilityDarkerSystemColorsEnabled,
	UIAccessibilityDarkerSystemColorsStatusDidChangeNotification,
	UIAccessibilityIsReduceMotionEnabled, UIAccessibilityIsReduceTransparencyEnabled,
	UIAccessibilityReduceMotionStatusDidChangeNotification,
	UIAccessibilityReduceTransparencyStatusDidChangeNotification,
	UIContentSizeCategoryDidChangeNotification, UICoordinateSpace, UIFontMetrics,
	UIKeyboardFrameEndUserInfoKey, UIKeyboardWillChangeFrameNotification, UITraitEnvironment,
	UIUserInterfaceStyle,
};
use ruvo_platform::{ColorScheme, Event, Insets, Viewport};
use ruvo_shell_ios::viewport::{Rect, keyboard_height};

use super::controller::RootController;

impl RootController {
	/// キーボードと、アクセシビリティ設定の変化を受け取り始める。
	pub fn observe_notifications(&self) {
		let center = NSNotificationCenter::defaultCenter();

		// SAFETY: 登録するメソッドはどれも NSNotification を1つ受け取る。通知は
		// メインスレッドから送られ、解放された相手への通知は OS が自動で止める。
		unsafe {
			center.addObserver_selector_name_object(
				self,
				sel!(keyboardWillChangeFrame:),
				Some(UIKeyboardWillChangeFrameNotification),
				None,
			);

			for name in [
				UIAccessibilityReduceMotionStatusDidChangeNotification,
				UIAccessibilityReduceTransparencyStatusDidChangeNotification,
				UIAccessibilityDarkerSystemColorsStatusDidChangeNotification,
				UIContentSizeCategoryDidChangeNotification,
			] {
				center.addObserver_selector_name_object(
					self,
					sel!(accessibilityChanged:),
					Some(name),
					None,
				);
			}
		}
	}

	/// 画面の状態を調べ、変わっていれば Engine に渡す。最初の1回は Engine を起動する。
	pub fn update_viewport(&self) {
		let Some(viewport) = self.measure() else {
			return;
		};

		if self.ivars().viewport.replace(Some(viewport)) == Some(viewport) {
			return;
		}

		if self.ivars().host.borrow().is_none() {
			self.start(viewport);
		} else {
			self.send(Event::Viewport(viewport));
		}
	}

	/// 画面の状態を集める。大きさが決まっていなければ `None`。
	fn measure(&self) -> Option<Viewport> {
		let view = self.text_view();
		let screen = view.window()?.windowScene()?.screen();
		let bounds = view.bounds();

		if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
			return None;
		}

		let keyboard = view.convertRect_fromCoordinateSpace(
			self.ivars().keyboard.get(),
			&screen.coordinateSpace(),
		);
		// シートへ移した描画面は、移す前の範囲で配置する。
		let insets = self.sheet_insets().unwrap_or_else(|| view.safeAreaInsets());
		// SAFETY: 引数のないプロパティを、メインスレッドで読むだけである。
		let style = unsafe { self.traitCollection().userInterfaceStyle() };

		Some(Viewport {
			width: bounds.size.width as f32,
			height: bounds.size.height as f32,
			scale: screen.scale() as f32,
			safe_area: Insets {
				top: insets.top as f32,
				right: insets.right as f32,
				bottom: insets.bottom as f32,
				left: insets.left as f32,
			},
			keyboard_height: keyboard_height(rect(bounds), rect(keyboard)) as f32,
			color_scheme: match style {
				UIUserInterfaceStyle::Dark => ColorScheme::Dark,
				_ => ColorScheme::Light,
			},
			reduced_motion: UIAccessibilityIsReduceMotionEnabled(),
			font_scale: font_scale(),
			high_contrast: UIAccessibilityDarkerSystemColorsEnabled(),
			reduced_transparency: UIAccessibilityIsReduceTransparencyEnabled(),
			touch: true,
			// 折り目の位置を知らせる公開 API はない。
			fold: None,
		})
	}
}

/// 利用者が選んだ文字の大きさを、標準を1とする倍率で返す。
///
/// UIKit は結果を画素の単位に丸めるので、大きな値で求めて誤差を小さくする。
fn font_scale() -> f32 {
	const BASE: f64 = 1000.0;

	(UIFontMetrics::defaultMetrics().scaledValueForValue(BASE) / BASE) as f32
}

/// 通知から、変化が終わった後のキーボードの位置を取り出す。
pub fn keyboard_frame(notification: &NSNotification) -> CGRect {
	// SAFETY: 定数の参照は UIKit が用意し、変更されない。
	let key: &AnyObject = unsafe { UIKeyboardFrameEndUserInfoKey };

	notification
		.userInfo()
		.and_then(|info| info.objectForKey(key))
		.and_then(|value| value.downcast::<NSValue>().ok())
		// SAFETY: このキーの値は、常に CGRect を包んだ NSValue である。
		.map_or(CGRect::ZERO, |value| unsafe { value.CGRectValue() })
}

/// 計算用の矩形に直す。
fn rect(rect: CGRect) -> Rect {
	Rect {
		x: rect.origin.x,
		y: rect.origin.y,
		width: rect.size.width,
		height: rect.size.height,
	}
}
