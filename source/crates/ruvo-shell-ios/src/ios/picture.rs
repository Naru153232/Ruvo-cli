//! 画像ファイルを、描画で使う画素にする。
//!
//! 主な機能
//! - PNG、JPEG、HEIC など、OS が対応する形式の読み込み
//! - 写真の向きの補正
//! - 画面を止めないための、別スレッドでの展開
//! - アルファ乗算済みの RGBA8 への変換

use ruvo_platform::msg;
use std::ffi::c_void;
use std::sync::Arc;

use dispatch2::{
	DispatchQoS, DispatchQueue, DispatchQueueAttr, GlobalQueueIdentifier, MainThreadBound,
};
use objc2::rc::{Weak, autoreleasepool};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
	CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::NSData;
use objc2_ui_kit::{UIGraphicsPopContext, UIGraphicsPushContext, UIImage};
use ruvo_platform::{ImageId, Size};
use ruvo_render_cpu::DecodedImage as Picture;
use ruvo_shell_ios::decoding::Decode;

use super::controller::RootController;

/// 画素数の上限。これより大きいと、展開しただけで約200MBになる。
const MAX_PIXELS: usize = 50_000_000;

/// 展開した画像の、長い辺の上限。これより大きい写真は縮めて展開し、1枚を約16MBまでに抑える。
///
/// カメラの写真(約4000×3000)をそのまま展開すると1枚で約48MBになり、数枚でアプリが
/// 終了させられる。画面より大きく広げたときは、描画器が元のファイルから展開し直す。
const MAX_SIDE: u16 = 2048;

/// 描画の途中で展開し直す。途中で作る大きなオブジェクトを、次の画像の前に解放する。
///
/// 拡大した写真は [`MAX_SIDE`] より大きく展開することもある。その分は、画面から外れれば手放せる。
pub(super) fn decode_again(data: &[u8], max: u16) -> Option<Picture> {
	autoreleasepool(|_| decode(data, max).ok())
}

/// ファイルの中身を、長い辺が `max` 画素に収まるように展開する。
fn decode(data: &[u8], max: u16) -> Result<Picture, String> {
	let image = UIImage::imageWithData(&NSData::with_bytes(data)).ok_or(msg!("image.format"))?;
	// SAFETY: 引数のないプロパティを読むだけである。UIImage はどのスレッドからも読める。
	let size = unsafe { image.size() };
	let side = |length: f64| {
		let side = length.round();

		(side >= 1.0 && side <= f64::from(u16::MAX)).then_some(side as u16)
	};
	let (Some(width), Some(height)) = (side(size.width), side(size.height)) else {
		return Err(msg!("image.size_range").into());
	};
	let count = usize::from(width) * usize::from(height);

	if count > MAX_PIXELS {
		return Err(msg!("image.too_large").into());
	}

	let natural = Size {
		width: width.into(),
		height: height.into(),
	};
	// 縦横比を保って、上限に収まる大きさに縮める。
	let ratio = (f64::from(max) / f64::from(width.max(height))).min(1.0);
	let fit = |length: u16| (f64::from(length) * ratio).round().max(1.0) as u16;
	let (width, height) = (fit(width), fit(height));
	let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];

	draw(&image, &mut pixels, width, height)?;
	Ok(Picture {
		width,
		height,
		pixels,
		natural,
	})
}

/// 画像を画素の並びに描く。UIImage に描かせるので、写真の向きも正しくなる。
pub(super) fn draw(
	image: &UIImage,
	pixels: &mut [u8],
	width: u16,
	height: u16,
) -> Result<(), String> {
	// SAFETY: 定数の参照は CoreGraphics が用意し、変更されない。
	let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
	let (columns, rows) = (usize::from(width), usize::from(height));

	assert_eq!(pixels.len(), columns * rows * 4);
	// SAFETY: 渡す領域の大きさは上で確かめた。context はこの関数の中で解放され、
	// pixels より長く残らない。
	let context = unsafe {
		CGBitmapContextCreate(
			pixels.as_mut_ptr().cast::<c_void>(),
			columns,
			rows,
			8,
			columns * 4,
			space.as_deref(),
			CGImageAlphaInfo::PremultipliedLast.0,
		)
	}
	.ok_or(msg!("image.decode"))?;
	let (width, height) = (f64::from(width), f64::from(height));

	// CoreGraphics は下が原点、UIKit は上が原点なので、上下を入れ替える。
	CGContext::translate_ctm(Some(&context), 0.0, height);
	CGContext::scale_ctm(Some(&context), 1.0, -1.0);
	let rect = CGRect::new(CGPoint::ZERO, CGSize::new(width, height));

	// SAFETY: 有効な context を積み、描いた直後に必ず降ろす。積む先はスレッドごとに分かれ、
	// UIKit はこの2つの関数を、メイン以外のスレッドからも呼べると定めている。
	unsafe { UIGraphicsPushContext(&context) };
	image.drawInRect(rect);
	// SAFETY: 直前に積んだものを降ろす。
	unsafe { UIGraphicsPopContext() };
	Ok(())
}

impl RootController {
	/// 画像を別のスレッドで1枚ずつ展開し、できたものから描画側に渡す。
	pub fn decode_images(&self, images: Vec<Decode>) {
		if images.is_empty() {
			return;
		}

		// 大きな画像のメモリが重ならないよう、依頼が続いても順に処理する。
		let queue = self.ivars().decoder.get_or_init(|| {
			let quality = GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated);
			let target = DispatchQueue::global_queue(quality);

			DispatchQueue::new_with_target(
				"dev.ruvo.images",
				DispatchQueueAttr::SERIAL,
				Some(&target),
			)
		});
		// 別スレッドには弱参照だけを渡し、使うのも解放するのもメインスレッドに限る。
		let controller = Weak::from_retained(&self.retain());
		let controller = Arc::new(MainThreadBound::new(controller, self.mtm()));

		queue.exec_async(move || {
			for Decode { token, bytes } in images {
				// 待つ間に最後の要素も消えたら、展開せずに次の依頼を処理する。
				let Some(data) = bytes.upgrade() else {
					continue;
				};

				// 途中で作られる大きなオブジェクトを、次の画像の前に解放する。
				// 失敗しても結果を必ず返し、画像を待つ要素を残さない。
				let result = ruvo_host_apple::callback_or(
					|| autoreleasepool(|_| decode(&data, MAX_SIDE)),
					|| Err(msg!("image.decode").into()),
				);
				let controller = controller.clone();

				DispatchQueue::main().exec_async(move || {
					ruvo_host_apple::callback(move || {
						let Some(mtm) = MainThreadMarker::new() else {
							return;
						};

						if let Some(controller) = controller.get(mtm).load() {
							controller.image_decoded(token, result);
						}
					});
				});
			}
		});
	}

	/// 非同期の結果を独立した関数から渡し、drive の型を再帰的に展開しない。
	fn image_decoded(&self, id: ImageId, result: Result<Picture, String>) {
		self.drive(move |host| host.image_decoded(id, result));
	}
}
