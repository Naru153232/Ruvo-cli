//! macOS と iOS で共用する表示処理。Core Graphics に渡す領域に直接描画する。
//! 描き終えた画素は、画像が解放されるまで変更しない。解放の通知を受けた領域だけを次の描画で使う。
//! 部分再描画が有効なら、描画器は次の画面で変わらない部分をそこから写す。無効ならすぐに手放す。
#![cfg(any(target_os = "macos", target_os = "ios"))]

mod overlays;
mod pool;
pub use overlays::overlays;

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex, PoisonError};

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
	CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
	kCGColorSpaceSRGB,
};
use objc2_quartz_core::{CALayer, CATransaction};
use ruvo_platform::Scene;
use ruvo_render_cpu::CpuRenderer;

use pool::Surface;

/// メインスレッドでレイヤーの画像を差し替える。OS の既定のフェードは付けない。
pub fn present(layer: &CALayer, image: &CGImage) {
	CATransaction::begin();
	CATransaction::setDisableActions(true);
	// SAFETY: メインスレッド上のレイヤーは contents に指定した CGImage の参照を保持する。
	unsafe { layer.setContents(Some(image.as_ref())) };
	CATransaction::commit();
}

/// この値を手放すまでのレイヤーの変更を、1回の画面の更新にまとめる。動きは付けない。
pub fn batch() -> Batch {
	CATransaction::begin();
	CATransaction::setDisableActions(true);
	Batch
}

/// [`batch`] と同じだが、暗黙の動きは止めない。OS の部品の動きも一緒にまとめるときに使う。
pub fn together() -> Batch {
	CATransaction::begin();
	Batch
}

/// [`batch`] の終わりで変更を反映する。
pub struct Batch;

impl Drop for Batch {
	/// まとめた変更を反映する。
	fn drop(&mut self) {
		CATransaction::commit();
	}
}

/// 使い回すために残した領域を手放す。メモリを空けるときと、背面に移るときに呼ぶ。
///
/// 表示中の画像は変わらない。その領域は、OS が画像を解放したときに残さず手放す。
pub fn trim() {
	pool::clear();
}

/// 描き終えて、以後変更しない画素。画像と同じ領域を指すので、画面1枚分を余分に使わない。
struct Drawn(Arc<Surface>);

impl AsRef<[u8]> for Drawn {
	/// 画素を読み取り専用で貸す。
	fn as_ref(&self) -> &[u8] {
		self.0.pixels()
	}
}

/// OS が読んでいる間だけ参照を預かる。作成失敗時に解放通知が来ても来なくても回収できる。
/// 通常は表示中の数枚だけ。画素の本体を複製したり、フレームごとに管理領域を確保したりしない。
static PROVIDERS: Mutex<Vec<Arc<Surface>>> = Mutex::new(Vec::new());

/// 参照の取り出しは一度だけ。OS の呼び出しと領域の返却中にはロックを持たない。
fn relinquish(info: *mut c_void) {
	let mut live = PROVIDERS.lock().unwrap_or_else(PoisonError::into_inner);
	let found = live
		.iter()
		.position(|item| Arc::as_ptr(item).cast::<c_void>() == info.cast_const());
	let released = found.map(|index| live.swap_remove(index));

	drop(live);
	drop(released);
}

/// Core Graphics が画素を読み終えた。同じ通知が重なっても生ポインターを読み書きしない。
extern "C-unwind" fn release(info: *mut c_void, _data: NonNull<c_void>, _size: usize) {
	relinquish(info);
}

/// 画素は画像の解放まで PROVIDERS が読み取り専用で保持する。
fn provider(surface: &Arc<Surface>) -> Option<CFRetained<CGDataProvider>> {
	let pixels = surface.pixels();
	let info = Arc::as_ptr(surface).cast_mut().cast::<c_void>();

	{
		let mut live = PROVIDERS.lock().unwrap_or_else(PoisonError::into_inner);

		live.try_reserve(1).ok()?;
		live.push(Arc::clone(surface));
	}

	// SAFETY: 読み取り専用の領域は作成中は呼び出し側、成功後は解放通知まで PROVIDERS が保つ。
	// info は領域を特定するための値であり、所有権の復元やポインターの参照は行わない。
	let result = unsafe {
		CGDataProvider::with_data(info, pixels.as_ptr().cast(), pixels.len(), Some(release))
	};

	if result.is_none() {
		relinquish(info);
	}

	result
}

/// 表示用の領域に描く。画像の参照がすべて解放されるまで、次の描画で上書きしない。
pub fn image(renderer: &mut CpuRenderer, scene: &Scene) -> Option<CFRetained<CGImage>> {
	let (width, height) = CpuRenderer::dimensions(scene);
	let (width, height) = (usize::from(width), usize::from(height));
	let row = width.checked_mul(4)?;
	let len = row.checked_mul(height)?;
	let mut surface = Surface::new(len)?;

	// 使い回した領域には前の画素が残るが、描画器は必ず全体を書き換える。
	if !renderer.draw_into(scene, surface.pixels_mut()) {
		return None;
	}

	// ここからは画素を変更しない。画像、プロバイダー、領域の順に参照を保持する。
	let surface = Arc::new(surface);
	let provider = provider(&surface)?;

	renderer.keep(Box::new(Drawn(surface)));

	// SAFETY: システムが提供する色空間名の定数で、プロセスの寿命中に解放されない。
	let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
	let info = CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0);

	// SAFETY: 行の長さとデータ量は上で照合し、乗算済み RGBA8 で描いた。decode は不要。
	unsafe {
		CGImage::new(
			width,
			height,
			8,
			32,
			row,
			Some(&space),
			info,
			Some(&provider),
			ptr::null(),
			false,
			CGColorRenderingIntent::RenderingIntentDefault,
		)
	}
}
