//! OS のメモリ不足の知らせを別のスレッドで待ち、ウィンドウに伝える。
//!
//! 主な機能
//! - `LowMemoryResourceNotification` の監視と、知らせの間引き
//! - 終了時のスレッドの停止

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use ruvo_platform::MEMORY_WARNING_INTERVAL;
use windows::Win32::Foundation::{
	CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::Memory::{
	CreateMemoryResourceNotification, LowMemoryResourceNotification,
};
use windows::Win32::System::Threading::{
	CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::PCWSTR;

/// メモリが足りないことを、自分に知らせるメッセージ。
pub const WM_MEMORY: u32 = WM_APP + 9;

/// 通知と終了のイベントは監視スレッドが終わるまで保持する。
struct Events {
	low: isize,
	stop: isize,
	stopping: AtomicBool,
}

impl Drop for Events {
	fn drop(&mut self) {
		// SAFETY: 最後の所有者が手放したため、これ以降どちらの番号も使われない。
		unsafe {
			let _ = CloseHandle(HANDLE(self.low as *mut _));
			let _ = CloseHandle(HANDLE(self.stop as *mut _));
		}
	}
}

/// 動いている監視。手放すとスレッドを止める。
pub struct Monitor {
	events: Arc<Events>,
	thread: Option<JoinHandle<()>>,
}

impl Drop for Monitor {
	fn drop(&mut self) {
		self.events.stopping.store(true, Ordering::Release);

		// SAFETY: イベントは自分と待機中のスレッドで共有し、両方が手放すまで有効。
		if unsafe { SetEvent(HANDLE(self.events.stop as *mut _)) }.is_ok()
			&& let Some(thread) = self.thread.take()
		{
			let _ = thread.join();
		}
	}
}

/// 監視を始める。OS が用意できなければ None。
pub fn watch(window: HWND) -> Option<Monitor> {
	// SAFETY: 定数を渡して、この呼び出しが所有する番号を受け取る。
	let low = unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) }.ok()?;
	// SAFETY: 名前のない、手動で戻す出来事を作る。属性と名前は渡さない。
	let Ok(stop) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
		// SAFETY: 作ったばかりで、ほかに渡していない。
		let _ = unsafe { CloseHandle(low) };

		return None;
	};
	let events = Arc::new(Events {
		low: low.0 as isize,
		stop: stop.0 as isize,
		stopping: AtomicBool::new(false),
	});
	let worker = Arc::clone(&events);
	let window = window.0 as isize;
	let thread = thread::Builder::new()
		.spawn(move || wait(&worker, window))
		.ok()?;

	Some(Monitor {
		events,
		thread: Some(thread),
	})
}

/// 通知待ちは最大で 1 分。終了の通知自体が失敗しても監視を残さない。
fn wait(events: &Events, window: isize) {
	let low = HANDLE(events.low as *mut _);
	let stop = HANDLE(events.stop as *mut _);
	let interval = MEMORY_WARNING_INTERVAL.as_millis() as u32;

	while !events.stopping.load(Ordering::Acquire) {
		// 終了を先に置き、両方が届いているときは終わる。
		// SAFETY: low はこのスレッドだけが持つ。stop は、このスレッドの終了を待ってから閉じられる。
		let woke = unsafe { WaitForMultipleObjects(&[stop, low], false, interval) };

		if woke == WAIT_TIMEOUT {
			continue;
		}
		if woke.0 != WAIT_OBJECT_0.0 + 1 || events.stopping.load(Ordering::Acquire) {
			break;
		}

		// SAFETY: 番号だけを送る。閉じた後のウィンドウなら失敗するだけである。
		let _ = unsafe {
			PostMessageW(
				Some(HWND(window as *mut _)),
				WM_MEMORY,
				WPARAM(0),
				LPARAM(0),
			)
		};

		// 不足が続く間は知らせが立ったままなので、次まで間を空ける。
		// SAFETY: 上と同じく、stop はまだ閉じられていない。
		if unsafe { WaitForSingleObject(stop, interval) } != WAIT_TIMEOUT {
			break;
		}
	}
}
