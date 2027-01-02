//! ウィジェットの保存と更新を共通化する。OS の対応は組み立て時に判定する。

/// ホストで widgets が有効な場合だけ Platform の実装に加える。
#[macro_export]
macro_rules! platform_widgets {
	($widgets:ident) => {
		/// ウィジェットを持つ同梱版で、OS も対応するか。
		fn supports_widgets(&self) -> bool {
			self.$widgets.is_some()
		}

		/// 表示データを保存して、描き直しを頼む。Engine を呼び返さないので、その場で終える。
		fn update_widget(
			&mut self,
			name: &str,
			content: &str,
		) -> Result<(), ruvo_platform::DeviceError> {
			self.$widgets
				.as_ref()
				.ok_or(ruvo_platform::DeviceError::Unavailable)?
				.update(name, content)
		}
	};
}
