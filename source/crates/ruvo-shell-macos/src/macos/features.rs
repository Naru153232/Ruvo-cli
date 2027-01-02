//! TS の `ruvo/mac-os` から呼ばれる機能。
//!
//! 主な機能
//! - Dock の印、進み具合、右クリックのメニュー、跳ねる知らせ
//! - 画面上部のメニューバーに置く項目と、閉じても動かし続ける設定
//! - 色と書体のパネル、アプリの情報、印刷
//!
//! ツールバーは toolbar.rs に分けている。Engine の処理中には実行せず、次の番に行う。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{AllocAnyThread, DefinedClass, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
	NSApplication, NSColor, NSColorPanel, NSFont, NSFontManager, NSImage, NSImageScaling,
	NSImageView, NSMenu, NSMenuItem, NSPrintInfo, NSPrintOperation, NSPrintingPaginationMode,
	NSProgressIndicator, NSRequestUserAttentionType, NSStatusBar, NSStatusItem,
	NSVariableStatusItemLength, NSView,
};
use objc2_foundation::{
	NSNotificationCenter, NSObjectNSDelayedPerforming, NSPoint, NSRect, NSSize, NSString,
};
use ruvo_platform::{DeviceError, NativeCall, ServiceReply};
use serde_json::{Value, json};

use super::control::{color_text, ns_color, parse_color};
use super::toolbar::Toolbar;
use super::view::HostView;

/// SDK がこの機能を呼ぶときの名前。
pub const MODULE: &str = "mac";
/// メニュー1つに並べられる数。
const MAX_ITEMS: usize = 64;
/// 名前や番号の長さの上限。バイト数。
const MAX_TEXT: usize = 256;

/// メニューの1項目。None は区切り線。
type Entry = Option<(String, String)>;

/// この機能が持つ状態。
#[derive(Default)]
pub struct Features {
	/// まだ実行していない呼び出し。
	waiting: Vec<(u64, NativeCall)>,
	/// Dock のアイコンの右クリックに出すメニュー。
	dock: Option<Retained<NSMenu>>,
	dock_ids: Vec<String>,
	status: Option<Retained<NSStatusItem>>,
	status_ids: Vec<String>,
	/// 閉じるボタンで終了せず、隠すだけにするか。
	keep_running: bool,
	/// アクセントカラーの変化を受け取り始めたか。
	watching: bool,
	font: Option<Retained<NSFont>>,
	pub(super) toolbar: Option<Toolbar>,
}

/// 組み込んだ機能の名前に、この機能を加える。アプリの終了まで変わらない。
pub fn modules() -> &'static [&'static str] {
	static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

	NAMES.get_or_init(|| {
		let mut names = ruvo_native_apple::modules().to_vec();

		names.push(MODULE);
		names
	})
}

/// 1行の文字列の項目を読む。ないか null なら None、空や長すぎる値と制御文字は拒否する。
pub(super) fn optional<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, DeviceError> {
	let Some(value) = args.get(name).filter(|value| !value.is_null()) else {
		return Ok(None);
	};
	let value = value.as_str().ok_or(DeviceError::Invalid)?;

	if value.is_empty() || value.len() > MAX_TEXT || value.chars().any(char::is_control) {
		return Err(DeviceError::Invalid);
	}

	Ok(Some(value))
}

/// 必ず要る文字列の項目を読む。
pub(super) fn text<'a>(args: &'a Value, name: &str) -> Result<&'a str, DeviceError> {
	optional(args, name)?.ok_or(DeviceError::Invalid)
}

/// 配列の項目を読む。ないか null なら空にする。
pub(super) fn list<'a>(args: &'a Value, name: &str) -> Result<&'a [Value], DeviceError> {
	let Some(value) = args.get(name).filter(|value| !value.is_null()) else {
		return Ok(&[]);
	};
	let items = value.as_array().ok_or(DeviceError::Invalid)?;

	if items.len() > MAX_ITEMS {
		return Err(DeviceError::TooLarge);
	}

	Ok(items)
}

/// メニューの項目を読む。
fn entries(args: &Value) -> Result<Vec<Entry>, DeviceError> {
	list(args, "items")?
		.iter()
		.map(|item| {
			if item == "separator" {
				return Ok(None);
			}

			Ok(Some((
				text(item, "id")?.to_owned(),
				text(item, "title")?.to_owned(),
			)))
		})
		.collect()
}

/// SF Symbols の絵柄を読む。指定がなければ None、名前がなければ失敗にする。
pub(super) fn symbol(args: &Value, label: &str) -> Result<Option<Retained<NSImage>>, DeviceError> {
	let Some(name) = optional(args, "symbol")? else {
		return Ok(None);
	};

	NSImage::imageWithSystemSymbolName_accessibilityDescription(
		&NSString::from_str(name),
		Some(&NSString::from_str(label)),
	)
	.map(Some)
	.ok_or(DeviceError::Invalid)
}

/// 色を `#rrggbb` にする。
fn hex(color: &NSColor) -> Option<String> {
	let mut text = color_text(color)?;

	text.truncate("#rrggbb".len());
	Some(text)
}

/// `#rrggbb` を色にする。
fn color(value: &str) -> Result<Retained<NSColor>, DeviceError> {
	Some(value)
		.filter(|value| value.len() == "#rrggbb".len())
		.and_then(|value| ns_color(parse_color(value)))
		.ok_or(DeviceError::Invalid)
}

impl HostView {
	/// 呼び出しを預かり、次の番に順に実行する。
	pub(super) fn queue_feature(&self, token: u64, call: NativeCall) {
		self.ivars()
			.features
			.borrow_mut()
			.waiting
			.push((token, call));
		// SAFETY: 引数のない、このクラスのメソッドを、メインスレッドの次の番に呼ぶ。
		unsafe {
			self.performSelector_withObject_afterDelay(sel!(ruvoRunFeatures), None, 0.0);
		}
	}

	/// 預かった呼び出しを、届いた順に実行する。
	pub(super) fn run_features(&self) {
		let waiting = std::mem::take(&mut self.ivars().features.borrow_mut().waiting);

		for (token, call) in waiting {
			let result = serde_json::from_str(&call.args)
				.map_err(|_| DeviceError::Invalid)
				.and_then(|args| self.run_feature(&call.method, &args))
				.map(|value| ServiceReply::Json(value.to_string()));

			self.service_result(token, result);
		}
	}

	/// 手続きを1つ実行する。
	fn run_feature(&self, method: &str, args: &Value) -> Result<Value, DeviceError> {
		let app = NSApplication::sharedApplication(self.mtm());

		match method {
			"accentColor" => {
				self.watch_accent_color();
				return hex(&NSColor::controlAccentColor())
					.map(Value::String)
					.ok_or(DeviceError::Unavailable);
			}
			"setBadge" => {
				let label = optional(args, "text")?.map(NSString::from_str);

				app.dockTile().setBadgeLabel(label.as_deref());
			}
			"setProgress" => self.set_progress(args)?,
			"setDockMenu" => {
				let (menu, ids) = self.feature_menu(&entries(args)?, sel!(ruvoDockChosen:));
				let mut features = self.ivars().features.borrow_mut();

				features.dock = (!ids.is_empty()).then_some(menu);
				features.dock_ids = ids;
			}
			"requestAttention" => {
				let is_critical = args.get("critical") == Some(&Value::Bool(true));

				app.requestUserAttention(if is_critical {
					NSRequestUserAttentionType::CriticalRequest
				} else {
					NSRequestUserAttentionType::InformationalRequest
				});
			}
			"setMenuBarItem" => self.set_status_item(args)?,
			"removeMenuBarItem" => {
				self.remove_status_item();
				// 戻す手段のないまま隠れ続けないようにする。
				self.ivars().features.borrow_mut().keep_running = false;
				self.show_window();
			}
			"setKeepRunning" => {
				let is_enabled = args
					.get("enabled")
					.and_then(Value::as_bool)
					.ok_or(DeviceError::Invalid)?;

				self.ivars().features.borrow_mut().keep_running = is_enabled;
			}
			"showWindow" => self.show_window(),
			"quit" => app.terminate(None),
			"setToolbar" => self.set_toolbar(args)?,
			"showColors" => self.show_colors(args)?,
			"showFonts" => self.show_fonts(args)?,
			"showAbout" => app.orderFrontStandardAboutPanel(None),
			"print" => self.print_window()?,
			_ => return Err(DeviceError::Unavailable),
		}

		Ok(Value::Null)
	}

	/// 値をアプリの受け取り口に渡す。
	pub(super) fn emit_feature(&self, name: &str, data: &Value) {
		self.native_event(MODULE, name, &data.to_string());
	}

	/// 選ぶと `action` を呼ぶメニューを作る。項目の番号は、返した名前の並びの位置。
	fn feature_menu(&self, entries: &[Entry], action: Sel) -> (Retained<NSMenu>, Vec<String>) {
		let mtm = self.mtm();
		let menu = NSMenu::new(mtm);
		let mut ids = Vec::new();

		// 使えるかどうかを、AppKit に決めさせない。
		menu.setAutoenablesItems(false);

		for entry in entries {
			let Some((id, title)) = entry else {
				menu.addItem(&NSMenuItem::separatorItem(mtm));
				continue;
			};
			// SAFETY: 渡すのは、項目を1つ受け取る、このクラスのメソッドである。
			let item = unsafe {
				NSMenuItem::initWithTitle_action_keyEquivalent(
					NSMenuItem::alloc(mtm),
					&NSString::from_str(title),
					Some(action),
					&NSString::new(),
				)
			};

			// SAFETY: 項目は対象を弱く参照する。対象のビューは、呼ばれるメソッドを実装している。
			unsafe { item.setTarget(Some(self)) };
			item.setTag(ids.len() as isize);
			menu.addItem(&item);
			ids.push(id.clone());
		}

		(menu, ids)
	}

	/// Dock のアイコンの右クリックに出すメニュー。
	pub(super) fn dock_menu(&self) -> Option<Retained<NSMenu>> {
		self.ivars().features.borrow().dock.clone()
	}

	/// Dock のメニューの項目が選ばれた。
	pub(super) fn dock_chosen(&self, item: &NSMenuItem) {
		let id = usize::try_from(item.tag())
			.ok()
			.and_then(|at| self.ivars().features.borrow().dock_ids.get(at).cloned());

		if let Some(id) = id {
			self.emit_feature("dockMenu", &json!(id));
		}
	}

	/// Dock のアイコンの下に、進み具合の棒を重ねる。
	fn set_progress(&self, args: &Value) -> Result<(), DeviceError> {
		let mtm = self.mtm();
		let app = NSApplication::sharedApplication(mtm);
		let tile = app.dockTile();
		let value = match args.get("value") {
			None | Some(Value::Null) => None,
			Some(value) => Some(
				value
					.as_f64()
					.filter(|value| (0.0..=1.0).contains(value))
					.ok_or(DeviceError::Invalid)?,
			),
		};

		match value {
			Some(value) => {
				let size = tile.size();
				let view = NSImageView::new(mtm);
				let bar = NSProgressIndicator::new(mtm);

				view.setFrame(NSRect::new(NSPoint::ZERO, size));
				view.setImage(app.applicationIconImage().as_deref());
				view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
				bar.setIndeterminate(false);
				bar.setMinValue(0.0);
				bar.setMaxValue(1.0);
				bar.setDoubleValue(value);
				bar.setFrame(NSRect::new(
					NSPoint::new(size.width * 0.1, size.height * 0.08),
					NSSize::new(size.width * 0.8, 20.0),
				));
				view.addSubview(&bar);
				tile.setContentView(Some(&view));
			}
			None => tile.setContentView(None),
		}

		tile.display();
		Ok(())
	}

	/// 画面上部のメニューバーに項目を出すか、内容を置き換える。
	fn set_status_item(&self, args: &Value) -> Result<(), DeviceError> {
		let mtm = self.mtm();
		let title = optional(args, "title")?;
		let tooltip = optional(args, "tooltip")?;
		let image = symbol(args, tooltip.or(title).unwrap_or_default())?;
		let entries = entries(args)?;

		// 何も見えない項目は、押す場所が分からない。
		if title.is_none() && image.is_none() {
			return Err(DeviceError::Invalid);
		}

		let (menu, ids) = self.feature_menu(&entries, sel!(ruvoStatusChosen:));
		// AppKit が呼び返しても重ならないよう、項目を控えて借用を終えてから内容を変える。
		let shown = self.ivars().features.borrow().status.clone();
		let item = shown.unwrap_or_else(|| {
			NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength)
		});

		self.ivars().features.borrow_mut().status = Some(item.clone());

		// メニューを付けると、押したときの action は呼ばれない。
		item.setMenu((!ids.is_empty()).then_some(&*menu));

		if let Some(button) = item.button(mtm) {
			button.setTitle(&NSString::from_str(title.unwrap_or_default()));
			button.setImage(image.as_deref());
			button.setToolTip(tooltip.map(NSString::from_str).as_deref());

			// SAFETY: 送り手を1つ受け取る、このクラスのメソッドである。NSControl は相手を保持しない。
			// 項目はこのビューの状態が持ち、先に破棄される。
			unsafe {
				button.setTarget(Some(self));
				button.setAction(Some(sel!(ruvoStatusPressed:)));
			}
		}

		self.ivars().features.borrow_mut().status_ids = ids;
		Ok(())
	}

	/// メニューバーの項目を消す。ないときは何もしない。
	pub(super) fn remove_status_item(&self) {
		let item = {
			let mut features = self.ivars().features.borrow_mut();

			features.status_ids.clear();
			features.status.take()
		};

		if let Some(item) = item {
			NSStatusBar::systemStatusBar().removeStatusItem(&item);
		}
	}

	/// メニューバーの項目のメニューが選ばれた。
	pub(super) fn status_chosen(&self, item: &NSMenuItem) {
		let id = usize::try_from(item.tag())
			.ok()
			.and_then(|at| self.ivars().features.borrow().status_ids.get(at).cloned());

		if let Some(id) = id {
			self.emit_feature("menuBar", &json!(id));
		}
	}

	/// 閉じるボタンで終了せずに隠すか。メニューバーの項目がなければ、戻せないので終了する。
	pub(super) fn keeps_running(&self) -> bool {
		let features = self.ivars().features.borrow();

		features.keep_running && features.status.is_some()
	}

	/// 隠れているか、しまったウィンドウを前に出す。
	pub(super) fn show_window(&self) {
		let Some(window) = self.window() else {
			return;
		};

		if window.isMiniaturized() {
			window.deminiaturize(None);
		}

		window.makeKeyAndOrderFront(None);
		#[allow(deprecated)]
		NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
	}

	/// 利用者がアクセントカラーを変えたことを受け取る。
	fn watch_accent_color(&self) {
		if std::mem::replace(&mut self.ivars().features.borrow_mut().watching, true) {
			return;
		}

		// SAFETY: 通知を1つ受け取る、このクラスのメソッドである。通知センターは観察者を弱く参照する。
		unsafe {
			NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
				self,
				sel!(ruvoColorsChanged:),
				Some(objc2_app_kit::NSSystemColorsDidChangeNotification),
				None,
			);
		}
	}

	/// アクセントカラーが変わった。
	pub(super) fn accent_changed(&self) {
		if let Some(color) = hex(&NSColor::controlAccentColor()) {
			self.emit_feature("accentColor", &json!(color));
		}
	}

	/// 色のパネルを開く。選ぶたびに知らせる。
	fn show_colors(&self, args: &Value) -> Result<(), DeviceError> {
		let first = optional(args, "color")?.map(color).transpose()?;
		let panel = NSColorPanel::sharedColorPanel(self.mtm());

		// 前の相手に、最初の色を知らせない。
		// SAFETY: パネルは相手を保持しない。このビューはアプリの終了まで生きている。
		unsafe {
			panel.setTarget(None);

			if let Some(first) = first {
				panel.setColor(&first);
			}

			panel.setTarget(Some(self));
			panel.setAction(Some(sel!(ruvoColorChosen:)));
		}

		panel.setContinuous(true);
		panel.orderFront(None);
		Ok(())
	}

	/// 色のパネルで色が選ばれた。
	pub(super) fn color_chosen(&self) {
		if let Some(color) = hex(&NSColorPanel::sharedColorPanel(self.mtm()).color()) {
			self.emit_feature("color", &json!(color));
		}
	}

	/// 書体のパネルを開く。選ぶたびに知らせる。
	fn show_fonts(&self, args: &Value) -> Result<(), DeviceError> {
		let size = match args.get("size").filter(|size| !size.is_null()) {
			Some(size) => size
				.as_f64()
				.filter(|size| (1.0..=1000.0).contains(size))
				.ok_or(DeviceError::Invalid)?,
			None => NSFont::systemFontSize(),
		};
		let font = match optional(args, "family")? {
			Some(name) => NSFont::fontWithName_size(&NSString::from_str(name), size)
				.ok_or(DeviceError::Invalid)?,
			None => NSFont::systemFontOfSize(size),
		};
		let manager = NSFontManager::sharedFontManager(self.mtm());

		// SAFETY: 送り手を1つ受け取る、このクラスのメソッドである。相手は弱く参照される。
		unsafe {
			manager.setTarget(Some(self));
			manager.setAction(sel!(ruvoFontChosen:));
		}

		manager.setSelectedFont_isMultiple(&font, false);
		self.ivars().features.borrow_mut().font = Some(font);
		// SAFETY: 引数は使われないので nil でよい。
		unsafe { manager.orderFrontFontPanel(None) };
		Ok(())
	}

	/// 書体のパネルで書体が選ばれた。
	pub(super) fn font_chosen(&self, manager: &NSFontManager) {
		let Some(old) = self.ivars().features.borrow().font.clone() else {
			return;
		};
		let font = manager.convertFont(&old);
		let family = font.familyName().map(|name| name.to_string());
		let data = json!({
			"family": family,
			"name": font.fontName().to_string(),
			"size": font.pointSize(),
		});

		self.ivars().features.borrow_mut().font = Some(font);
		self.emit_feature("font", &data);
	}

	/// 表示中の画面を、1枚に収めて印刷する画面を開く。
	fn print_window(&self) -> Result<(), DeviceError> {
		let window = self.window().ok_or(DeviceError::Unavailable)?;
		let image = self
			.ivars()
			.image
			.borrow()
			.clone()
			.ok_or(DeviceError::Unavailable)?;
		let size = self.bounds().size;
		let picture = NSImage::initWithCGImage_size(NSImage::alloc(), &image, size);
		let view = NSImageView::new(self.mtm());
		let info = NSPrintInfo::sharedPrintInfo();

		view.setFrame(NSRect::new(NSPoint::ZERO, size));
		view.setImage(Some(&picture));
		info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
		info.setVerticalPagination(NSPrintingPaginationMode::Fit);

		let view: &NSView = &view;
		let operation = NSPrintOperation::printOperationWithView_printInfo(view, &info);

		// SAFETY: 代理を渡さないので、終わりの通知は呼ばれない。
		unsafe {
			operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
				&window,
				None,
				None,
				std::ptr::null_mut(),
			);
		}

		Ok(())
	}

	/// 終了の前に、画面の外に出したものを片付ける。
	pub(super) fn close_features(&self) {
		self.remove_status_item();
		NSApplication::sharedApplication(self.mtm())
			.dockTile()
			.setBadgeLabel(None);
		// SAFETY: 引数も戻り値もない、NSObject のクラスメソッドで、このビューの予約だけを消す。
		let _: () = unsafe {
			msg_send![
				objc2::class!(NSObject),
				cancelPreviousPerformRequestsWithTarget: self,
				selector: sel!(ruvoRunFeatures),
				object: std::ptr::null::<AnyObject>()
			]
		};
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 区切り線と項目を読み、名前のない項目は断る。
	#[test]
	fn reads_entries() {
		let args = json!({ "items": [{ "id": "a", "title": "A" }, "separator"] });

		assert_eq!(
			entries(&args),
			Ok(vec![Some(("a".to_owned(), "A".to_owned())), None])
		);
		assert_eq!(entries(&json!({})), Ok(Vec::new()));
		assert_eq!(
			entries(&json!({ "items": [{ "id": "a" }] })),
			Err(DeviceError::Invalid)
		);
	}

	/// 色は `#rrggbb` だけを受け取り、同じ文字に戻る。
	#[test]
	fn converts_colors() {
		assert_eq!(hex(&color("#0a80ff").unwrap()).as_deref(), Some("#0a80ff"));
		assert!(color("red").is_err());
		assert!(color("#0a80f").is_err());
	}
}
