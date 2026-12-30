//! macOS と iOS で共用する表示処理。Core Graphics 用の領域に直接描画する。
//! 描き終えた画素は以後変更せず、レイヤーの画像に寿命を委ねる。
//! 部分再描画が有効なら、描画器は次の画面で変わらない部分をそこから写す。無効ならすぐに手放す。
#![cfg(any(target_os = "macos", target_os = "ios"))]

mod overlays;
pub use overlays::overlays;

use std::ptr;

use objc2_core_foundation::{CFMutableData, CFRetained};
use objc2_core_graphics::{
	CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
	kCGColorSpaceSRGB,
};
use objc2_quartz_core::{CALayer, CATransaction};
use ruvo_platform::Scene;
use ruvo_render_cpu::CpuRenderer;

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

/// 描き終えて、以後変更しない画素。画像と同じ領域を指すので、画面1枚分を余分に使わない。
struct Drawn(CFRetained<CFMutableData>);

impl AsRef<[u8]> for Drawn {
	/// 画素を読み取り専用で貸す。
	fn as_ref(&self) -> &[u8] {
		// SAFETY: image が描画を終えた後にだけ作る。可変借用は既に終わり、以後は誰も長さと中身を
		// 変えない。self が参照を保持するので、借用の間に領域は解放されない。
		unsafe { self.0.as_bytes_unchecked() }
	}
}

/// 表示用の画素バッファに描く。レイヤーの参照が解放されるまで次の描画で上書きしない。
pub fn image(renderer: &mut CpuRenderer, scene: &Scene) -> Option<CFRetained<CGImage>> {
	let (width, height) = CpuRenderer::dimensions(scene);
	let (width, height) = (usize::from(width), usize::from(height));
	let row = width.checked_mul(4)?;
	let len = row.checked_mul(height)?;
	let capacity = isize::try_from(len).ok()?;
	let data = CFMutableData::new(None, capacity)?;

	CFMutableData::set_length(Some(&data), capacity);
	let bytes = CFMutableData::mutable_byte_ptr(Some(&data));

	if bytes.is_null() || data.length() != capacity {
		return None;
	}

	// SAFETY: このスレッドで新規作成した data が初期化済みの len バイトを単独で所有する。
	// 描画中に長さを変えず、他へ渡さない。可変借用は draw_into の呼び出しで終わる。
	let pixels = unsafe { std::slice::from_raw_parts_mut(bytes, len) };

	if !renderer.draw_into(scene, pixels) {
		return None;
	}

	// ここからはデータを変更しない。画像とプロバイダーが順に参照を保持する。
	let provider = CGDataProvider::with_cf_data(Some(&data))?;

	renderer.keep(Box::new(Drawn(data)));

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
