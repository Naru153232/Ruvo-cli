//! 音声と動画を扱う。背面で再生を続けられるかはホストが決める。

/// ホストで media が有効な場合だけ Platform の実装に加える。
#[macro_export]
macro_rules! platform_media {
	($media:ident, background = $background:expr) => {
		/// 組み込んだ再生機能を返す。
		fn media_support(&self) -> ruvo_platform::MediaSupport {
			ruvo_platform::MediaSupport {
				audio: cfg!(feature = "audio"),
				video: cfg!(feature = "video"),
				background: $background,
			}
		}

		/// 準備を始める。AVPlayer は Engine を呼び返さないので、処理の途中でも扱える。
		fn open_media(
			&mut self,
			id: u64,
			_kind: ruvo_platform::MediaKind,
			source: ruvo_platform::MediaSource,
		) -> Result<(), ruvo_platform::DeviceError> {
			self.$media.open(id, source)
		}

		/// 開いた再生に指示する。
		fn control_media(&mut self, id: u64, command: ruvo_platform::MediaCommand) {
			self.$media.control(id, command);
		}
	};
}
