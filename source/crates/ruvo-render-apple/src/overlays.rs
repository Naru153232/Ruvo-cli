//! UIKit と AppKit が重ねる表示を、動画レイヤーの有無と一緒に渡す。

use ruvo_platform::{Overlay, OverlayContent, VideoFit};

/// 描画順を保ったまま、表示するレイヤーのない動画だけを取り除く。
pub fn overlays<L>(
	overlays: &[Overlay],
	video: impl Fn(u64, VideoFit) -> Option<L>,
) -> Vec<(Overlay, Option<L>)> {
	overlays
		.iter()
		.filter_map(|overlay| {
			let layer = match &overlay.content {
				OverlayContent::Video { media, fit, .. } => Some(video(*media, *fit)?),
				OverlayContent::Native { .. }
				| OverlayContent::Control(_)
				| OverlayContent::Glass { .. } => None,
			};

			Some((overlay.clone(), layer))
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::Rect;

	/// 動画機能がない場合でも部品は残り、ある場合は表示可能な動画だけが元の位置に入る。
	#[test]
	fn keeps_native_overlays_and_available_videos_in_order() {
		let layer = |node, content| Overlay {
			node,
			content,
			frame: Rect::default(),
			clip: Rect::default(),
			visible: true,
			blocked: false,
			lifted: false,
		};
		let video = |media| OverlayContent::Video {
			media,
			fit: VideoFit::Cover,
			controls: false,
		};
		let native = OverlayContent::Native {
			module: "tabBar".into(),
			data: "{}".into(),
			icons: Vec::new(),
		};
		let list = [layer(1, video(7)), layer(2, native), layer(3, video(8))];

		assert_eq!(
			overlays(&list, |_, _| None::<()>),
			[(list[1].clone(), None)]
		);
		assert_eq!(
			overlays(&list, |media, fit| (media == 8).then_some(fit)),
			[
				(list[1].clone(), None),
				(list[2].clone(), Some(VideoFit::Cover))
			]
		);
	}
}
