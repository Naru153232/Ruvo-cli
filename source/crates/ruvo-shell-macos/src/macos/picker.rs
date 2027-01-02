//! macOS の開く、保存するの画面をウィンドウのシートで出し、結果を Engine に返す。

use std::path::PathBuf;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadOnly, Message};
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::{NSArray, NSData, NSString};
use ruvo_platform::{DeviceError, PickKind, ServiceReply};
use ruvo_services_apple::files;

use super::view::HostView;

/// 開いている画面と、結果を返す番号。
pub struct Picking {
	token: u64,
	panel: Retained<NSSavePanel>,
}

impl HostView {
	/// 一件だけを選ぶ画面を出す。
	#[allow(deprecated)]
	pub fn open_picker(&self, token: u64, kind: PickKind) {
		let panel = NSOpenPanel::openPanel(self.mtm());

		panel.setCanChooseFiles(true);
		panel.setCanChooseDirectories(false);
		panel.setAllowsMultipleSelection(false);
		let kind = match kind {
			PickKind::Any => None,
			PickKind::Image => Some("public.image"),
			PickKind::Text => Some("public.text"),
		};

		if let Some(kind) = kind {
			let types = NSArray::from_retained_slice(&[NSString::from_str(kind)]);

			panel.setAllowedFileTypes(Some(&types));
		}

		self.show_panel(token, Retained::into_super(panel), None);
	}

	/// 名前の候補を入れた保存の画面を出し、選ばれた場所に書く。
	pub fn open_export(&self, token: u64, name: &str, data: &[u8]) {
		let panel = NSSavePanel::savePanel(self.mtm());

		panel.setNameFieldStringValue(&NSString::from_str(name));
		self.show_panel(token, panel, Some(data.to_vec()));
	}

	/// `data` があれば保存、なければ読み込みにする。
	fn show_panel(&self, token: u64, panel: Retained<NSSavePanel>, data: Option<Vec<u8>>) {
		let Some(window) = self.window() else {
			return self.service_result(token, Err(DeviceError::Unavailable));
		};

		if self.ivars().picker.borrow().is_some() {
			return self.service_result(token, Err(DeviceError::Busy));
		}

		let view = Weak::from_retained(&self.retain());
		let done = RcBlock::new(move |response: NSModalResponse| {
			ruvo_host_apple::callback(|| {
				if let Some(view) = view.load() {
					view.close_picker(token, response == NSModalResponseOK, data.as_deref());
				}
			});
		});

		self.ivars().picker.replace(Some(Picking {
			token,
			panel: panel.clone(),
		}));
		panel.beginSheetModalForWindow_completionHandler(&window, &done);
	}

	/// 今の画面の結果だけを一度返す。
	fn close_picker(&self, token: u64, chosen: bool, data: Option<&[u8]>) {
		let current = self
			.ivars()
			.picker
			.borrow_mut()
			.take_if(|item| item.token == token);
		let Some(picking) = current else {
			return;
		};
		let path: Option<PathBuf> = picking
			.panel
			.URL()
			.and_then(|url| url.path())
			.map(|path| PathBuf::from(path.to_string()));
		let result = match (chosen, path, data) {
			(false, _, _) => Err(DeviceError::Cancelled),
			(true, None, _) => Err(DeviceError::Io),
			(true, Some(path), None) => files::read(&path),
			(true, Some(path), Some(data)) => export(&path, data),
		};

		self.service_result(token, result);
	}

	/// 中止した画面を閉じる。結果は Engine が既に捨てている。
	pub fn cancel_picker(&self, token: u64) {
		let current = self
			.ivars()
			.picker
			.borrow_mut()
			.take_if(|item| item.token == token);

		if let (Some(picking), Some(window)) = (current, self.window()) {
			window.endSheet(&picking.panel);
		}
	}
}

/// 選ばれた場所に書き出す。別のファイルに書き終えてから差し替えるので、途中で失敗しても、
/// 前からあるファイルは壊れない。サンドボックスの中でも、OS が一時ファイルの場所を用意する。
fn export(path: &std::path::Path, data: &[u8]) -> Result<ServiceReply, DeviceError> {
	let path = NSString::from_str(path.to_str().ok_or(DeviceError::Io)?);

	if NSData::with_bytes(data).writeToFile_atomically(&path, true) {
		Ok(ServiceReply::Done)
	} else {
		Err(DeviceError::Io)
	}
}
