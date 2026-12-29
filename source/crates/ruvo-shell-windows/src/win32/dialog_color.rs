//! 色を選ぶ、OS のダイアログ。

use ruvo_platform::{DialogAnswer, DialogRequest};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::Dialogs::{
	CC_ANYCOLOR, CC_ENABLEHOOK, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};
use windows::Win32::UI::WindowsAndMessaging::WM_INITDIALOG;

use super::dialog::{Opened, cancel_button, default_button};
use super::window::Window;

/// ダイアログの下に並ぶ、利用者が作る色の数。
const CUSTOM: usize = 16;

/// 利用者が作る色の、最初の値。白にする。
const EMPTY: COLORREF = COLORREF(0x00ff_ffff);

/// `#rrggbbaa` を読む。形が違えば `None`。
fn parse(text: &str) -> Option<[u8; 4]> {
	let digits = text.strip_prefix('#').filter(|digits| digits.len() == 8)?;

	u32::from_str_radix(digits, 16).ok().map(u32::to_be_bytes)
}

/// 開いて、閉じるまで待つ。OS のダイアログは透明度を扱わないので、元の値を保つ。
pub fn open(window: &Window, request: &DialogRequest) -> DialogAnswer {
	let given = request.input.as_ref().and_then(|input| parse(&input.value));
	let [red, green, blue, alpha] = given.unwrap_or([0, 0, 0, 255]);
	let mut custom = [EMPTY; CUSTOM];
	let mut options = CHOOSECOLORW {
		lStructSize: size_of::<CHOOSECOLORW>() as u32,
		hwndOwner: window.handle.get(),
		// 下位から赤、緑、青の順に並ぶ。
		rgbResult: COLORREF(u32::from_le_bytes([red, green, blue, 0])),
		lpCustColors: custom.as_mut_ptr(),
		Flags: CC_ANYCOLOR | CC_ENABLEHOOK | CC_FULLOPEN | CC_RGBINIT,
		lCustData: LPARAM((&raw const *window) as isize),
		lpfnHook: Some(hook),
		..Default::default()
	};

	// SAFETY: 渡す値と利用者の色の並びは、ダイアログが閉じて関数が戻るまで有効である。
	let is_chosen = unsafe { ChooseColorW(&mut options) }.as_bool();

	if !is_chosen {
		return DialogAnswer {
			button: cancel_button(&request.buttons),
			text: String::new(),
		};
	}

	let [red, green, blue, _] = options.rgbResult.0.to_le_bytes();

	DialogAnswer {
		button: default_button(&request.buttons),
		text: format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}"),
	}
}

/// 作られたら、閉じる相手として覚える。ほかは OS の処理に任せる。
///
/// # Safety
///
/// `ChooseColorW` だけが、[`open`] の渡した値を付けて呼ぶこと。
unsafe extern "system" fn hook(dialog: HWND, message: u32, _: WPARAM, lparam: LPARAM) -> usize {
	if message == WM_INITDIALOG {
		// SAFETY: このメッセージの lparam は、open が渡した CHOOSECOLORW を指す。lCustData の
		// Window は、ダイアログが閉じるまで有効である。
		unsafe {
			let options = &*(lparam.0 as *const CHOOSECOLORW);
			let window = &*(options.lCustData.0 as *const Window);

			window.dialog_opened(Opened::Common(dialog));
		}
	}

	0
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 決まった形の色だけを読む。
	#[test]
	fn reads_colors() {
		assert_eq!(parse("#ff8000c0"), Some([255, 128, 0, 192]));

		for text in ["", "#fff", "ff8000c0", "#gg8000c0"] {
			assert_eq!(parse(text), None, "{text}");
		}
	}
}
