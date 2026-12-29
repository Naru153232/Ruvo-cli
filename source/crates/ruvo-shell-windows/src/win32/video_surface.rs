//! 動画を映す子ウィンドウを、描画面の上の要素の位置に置く。

use std::sync::OnceLock;

use ruvo_desktop::fit_video;
use ruvo_platform::{Overlay, OverlayContent, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, Result, w};

use super::Players;

/// 画素で表した左、上、幅、高さ。
type Pixels = [i32; 4];

/// 見える範囲のウィンドウと、その中の動画の大きさのウィンドウ。
pub struct Surface {
	clip: HWND,
	video: HWND,
	/// 動画の縦横の画素数。準備ができるまでは 0。
	pub size: (u32, u32),
	/// 映す要素。外れていれば `None`。
	overlay: Option<Overlay>,
	/// 最後に置いた、見える範囲と動画の位置。隠していれば `None`。
	placed: Option<(Pixels, Pixels)>,
}

/// 何も描かない子ウィンドウを作る。最初は、外側だけを隠しておく。
fn child(parent: HWND, visible: bool) -> Result<HWND> {
	static CLASS: OnceLock<u16> = OnceLock::new();

	let name = w!("RuvoVideo");
	let shown = if visible {
		WS_VISIBLE
	} else {
		WINDOW_STYLE::default()
	};

	// SAFETY: 登録する値と文字列は呼び出しの間有効で、関数はプログラムの終了まで残る。親は同じ
	// スレッドが作ったウィンドウである。
	unsafe {
		let instance = GetModuleHandleW(None)?.into();
		let class = CLASS.get_or_init(|| {
			RegisterClassExW(&WNDCLASSEXW {
				cbSize: size_of::<WNDCLASSEXW>() as u32,
				lpfnWndProc: Some(procedure),
				hInstance: instance,
				lpszClassName: name,
				..Default::default()
			})
		});

		if *class == 0 {
			return Err(Error::from_thread());
		}

		CreateWindowExW(
			WS_EX_NOPARENTNOTIFY,
			name,
			None,
			// 無効な子ウィンドウへのマウスの操作は、OS が親へ渡す。
			WS_CHILD | WS_DISABLED | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | shown,
			0,
			0,
			0,
			0,
			Some(parent),
			None,
			Some(instance),
			None,
		)
	}
}

/// すべて OS の標準の処理に任せる。
///
/// # Safety
///
/// OS だけが、登録したクラスのウィンドウについて呼ぶこと。
unsafe extern "system" fn procedure(
	handle: HWND,
	message: u32,
	wparam: WPARAM,
	lparam: LPARAM,
) -> LRESULT {
	// SAFETY: OS が届けた引数を変えずに返す。
	unsafe { DefWindowProcW(handle, message, wparam, lparam) }
}

/// 論理ピクセルの四角形を画素にする。隣の要素との間に隙間ができないよう、両端を丸める。
fn pixels(rect: Rect, scale: f32) -> Pixels {
	let at = |value: f32| (value * scale).round() as i32;
	let (left, top) = (at(rect.x), at(rect.y));

	[
		left,
		top,
		at(rect.x + rect.width) - left,
		at(rect.y + rect.height) - top,
	]
}

/// 重なる部分を返す。重ならなければ `None`。
fn intersect(a: Pixels, b: Pixels) -> Option<Pixels> {
	let left = a[0].max(b[0]);
	let top = a[1].max(b[1]);
	let width = (a[0] + a[2]).min(b[0] + b[2]) - left;
	let height = (a[1] + a[3]).min(b[1] + b[3]) - top;

	(width > 0 && height > 0).then_some([left, top, width, height])
}

impl Surface {
	/// 隠れたウィンドウを `parent` の中に作る。
	pub fn new(parent: HWND) -> Result<Self> {
		let clip = child(parent, false)?;
		// 内側を作れなくても、外側は手放すときに破棄する。
		let mut surface = Self {
			clip,
			video: HWND::default(),
			size: (0, 0),
			overlay: None,
			placed: None,
		};

		surface.video = child(clip, true)?;
		Ok(surface)
	}

	/// 再生に渡す、映す先のウィンドウの番号。
	pub fn target(&self) -> u64 {
		self.video.0 as u64
	}

	/// 要素の枠と見える範囲から、二つのウィンドウの位置を決める。見せないなら `None`。
	///
	/// 動画のない余白に背景が見えるよう、外側も動画のある部分だけにする。
	fn layout(&self, scale: f32) -> Option<(Pixels, Pixels)> {
		let overlay = self.overlay.as_ref().filter(|overlay| overlay.visible)?;
		let OverlayContent::Video { fit, .. } = &overlay.content else {
			return None;
		};
		let video = pixels(fit_video(overlay.frame, self.size, *fit)?, scale);
		let frame = intersect(pixels(overlay.frame, scale), pixels(overlay.clip, scale))?;
		let clip = intersect(frame, video)?;

		Some((
			clip,
			[video[0] - clip[0], video[1] - clip[1], video[2], video[3]],
		))
	}

	/// 位置が変わっていれば動かす。動画の大きさが変わったときは、新しい大きさを返す。
	fn place(&mut self, scale: f32) -> Option<RECT> {
		let next = self.layout(scale);
		let previous = std::mem::replace(&mut self.placed, next);

		if previous == next {
			return None;
		}

		let Some((clip, video)) = next else {
			// SAFETY: 自分のウィンドウを隠すだけである。
			let _ = unsafe { ShowWindow(self.clip, SW_HIDE) };

			return None;
		};
		let flags = SWP_NOACTIVATE | SWP_NOZORDER;

		// SAFETY: 自分のウィンドウの位置を変え、表示するだけである。
		unsafe {
			let _ = SetWindowPos(
				self.video, None, video[0], video[1], video[2], video[3], flags,
			);
			let _ = SetWindowPos(
				self.clip,
				None,
				clip[0],
				clip[1],
				clip[2],
				clip[3],
				flags | SWP_SHOWWINDOW,
			);
		}

		Some(RECT {
			left: 0,
			top: 0,
			right: video[2],
			bottom: video[3],
		})
	}
}

impl Drop for Surface {
	/// 内側のウィンドウも一緒に破棄される。
	fn drop(&mut self) {
		// SAFETY: 作ったスレッドで一度だけ破棄する。親が先に破棄していれば、失敗するだけである。
		let _ = unsafe { DestroyWindow(self.clip) };
	}
}

impl Players {
	/// 重ねる動画の一覧を覚える。一覧にないものは隠す。位置は [`Self::place`] で反映する。
	pub fn set_overlays(&self, overlays: &[Overlay]) {
		for (id, item) in self.items.borrow_mut().iter_mut() {
			if let Some(surface) = &mut item.surface {
				surface.overlay = overlays
					.iter()
					.find(
						|overlay| matches!(&overlay.content, OverlayContent::Video { media, .. } if media == id),
					)
					.cloned();
			}
		}
	}

	/// 動画の大きさが分かったときと、要素の位置や画面の倍率が変わったときに置き直す。
	pub fn place(&self, scale: f32) {
		// ウィンドウを動かす間に OS が別のメッセージを届けたら、外側の処理に任せる。
		let Ok(mut items) = self.items.try_borrow_mut() else {
			return;
		};

		for item in items.values_mut() {
			let Some(target) = item
				.surface
				.as_mut()
				.and_then(|surface| surface.place(scale))
			else {
				continue;
			};

			// SAFETY: 作ったスレッドで、呼び出しの間有効な四角形を渡す。元の画面全体を、
			// ウィンドウ全体に引き伸ばす。縦横比は、ウィンドウの大きさで合わせてある。
			let _ = unsafe { item.engine.UpdateVideoStream(None, Some(&target), None) };
		}
	}
}
