//! 通知の予約と中止を、OS に渡せる時点まで預かる。

/// ホストで notifications が有効な場合だけ Platform の実装に加える。
#[macro_export]
macro_rules! platform_notifications {
	($requests:ident) => {
		/// 通知センターを利用できるバンドルかを調べる。許可確認は行わない。
		fn supports_notifications(&self) -> bool {
			$crate::available()
		}

		/// OS からの再入を避けるため、ほかの画面操作と同じように一度預かる。
		fn start_notification(
			&mut self,
			request: ruvo_platform::NotificationRequest,
		) -> Result<(), ruvo_platform::DeviceError> {
			self.$requests.borrow_mut().notification = Some(request);
			Ok(())
		}

		/// OS に届く前の中止。処理開始後も所有者の消滅を確認する。
		fn cancel_notification(&mut self, token: u64) {
			self.$requests
				.borrow_mut()
				.notification
				.take_if(|request| request.token == token);
		}
	};
}
