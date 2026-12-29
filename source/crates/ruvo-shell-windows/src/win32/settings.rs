//! 画面の状態を Windows から読む。
//!
//! 主な機能
//! - 大きさ、倍率、配色、文字の大きさの読み取り
//! - 動きを減らす設定と、コントラストの設定の読み取り

use std::ffi::c_void;

use ruvo_platform::{ColorScheme, Viewport};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
	SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_ACTION,
	SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, PCWSTR, w};

use super::window::Window;

/// 利用者の設定から数値を読む。なければ `None`。
fn registry(path: PCWSTR, name: PCWSTR) -> Option<u32> {
	let mut value = 0u32;
	let mut size = size_of::<u32>() as u32;

	// SAFETY: 文字列は静的で、書き込み先は size バイトの領域である。種類も32ビットの数に限る。
	let result = unsafe {
		RegGetValueW(
			HKEY_CURRENT_USER,
			path,
			name,
			RRF_RT_REG_DWORD,
			None,
			Some((&raw mut value).cast::<c_void>()),
			Some(&mut size),
		)
	};

	result.is_ok().then_some(value)
}

/// システム全体の設定を `value` に読む。読めなければ `None`。
///
/// # Safety
///
/// `value` の型は、`action` が書き込む型と一致すること。
pub unsafe fn parameter<T>(
	action: SYSTEM_PARAMETERS_INFO_ACTION,
	size: u32,
	mut value: T,
) -> Option<T> {
	// SAFETY: 呼び出し条件のとおり、書き込み先は action に合う型の有効な領域である。
	let result = unsafe {
		SystemParametersInfoW(
			action,
			size,
			Some((&raw mut value).cast::<c_void>()),
			SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
		)
	};

	result.is_ok().then_some(value)
}

/// 「アニメーション効果」を切っているかを返す。
fn reduces_motion() -> bool {
	// SAFETY: この項目は BOOL を1つ書き込む。
	let animated = unsafe { parameter(SPI_GETCLIENTAREAANIMATION, 0, BOOL::default()) };

	animated.is_some_and(|animated| !animated.as_bool())
}

/// 「コントラスト テーマ」を使っているかを返す。
fn high_contrast() -> bool {
	let size = size_of::<HIGHCONTRASTW>() as u32;
	let empty = HIGHCONTRASTW {
		cbSize: size,
		..Default::default()
	};
	// SAFETY: この項目は、cbSize を設定した HIGHCONTRASTW に書き込む。
	let settings = unsafe { parameter(SPI_GETHIGHCONTRAST, size, empty) };

	settings.is_some_and(|settings| settings.dwFlags.contains(HCF_HIGHCONTRASTON))
}

/// アプリに暗い配色を使う設定かを返す。
fn is_dark() -> bool {
	let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

	registry(path, w!("AppsUseLightTheme")) == Some(0)
}

/// 「透明効果」を切っているかを返す。
fn reduces_transparency() -> bool {
	let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

	registry(path, w!("EnableTransparency")) == Some(0)
}

impl Window {
	/// 今の画面の状態を返す。最小化などで大きさがなければ `None`。
	pub fn read_viewport(&self) -> Option<Viewport> {
		let (width, height) = self.client_size();

		if width < 1 || height < 1 {
			return None;
		}

		let scale = self.scale();
		let mut viewport = Viewport::new(width as f32 / scale, height as f32 / scale, scale);
		let is_dark = is_dark();

		if is_dark {
			viewport.color_scheme = ColorScheme::Dark;
		}

		// 「テキストのサイズ」の設定は、100 から 225 の百分率で保存される。
		if let Some(percent) = registry(
			w!("Software\\Microsoft\\Accessibility"),
			w!("TextScaleFactor"),
		) {
			viewport.font_scale = percent.clamp(100, 225) as f32 / 100.0;
		}

		viewport.reduced_motion = reduces_motion();
		viewport.high_contrast = high_contrast();
		viewport.reduced_transparency = reduces_transparency();
		self.darken_title(is_dark);
		Some(viewport)
	}

	/// タイトルバーの配色を、アプリの配色に合わせる。対応しない Windows では何も起きない。
	fn darken_title(&self, is_dark: bool) {
		let value = BOOL::from(is_dark);

		// SAFETY: 値は BOOL を1つ渡す項目で、呼び出しの間有効である。
		let _ = unsafe {
			DwmSetWindowAttribute(
				self.handle.get(),
				DWMWA_USE_IMMERSIVE_DARK_MODE,
				(&raw const value).cast::<c_void>(),
				size_of::<BOOL>() as u32,
			)
		};
	}
}
