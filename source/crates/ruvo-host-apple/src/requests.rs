//! UIKit と AppKit のどちらでも Engine が戻ってから画面への依頼を反映する。

/// 撮影はホストが機能を選んだ場合だけ実装する。利用可否の照会と表示は各 OS が担当する。
#[macro_export]
macro_rules! platform_requests {
	($requests:ident) => {
		/// 撮影画面は Engine の処理が終わってから開く。
		#[cfg(feature = "camera")]
		fn start_capture(&mut self, token: u64) -> Result<(), ruvo_platform::DeviceError> {
			self.$requests.borrow_mut().capture.start(token);
			Ok(())
		}

		/// まだ開いていなければ依頼を取り下げ、許可待ちの撮影も止める。
		#[cfg(feature = "camera")]
		fn cancel_capture(&mut self, token: u64) {
			self.$requests.borrow_mut().capture.cancel(token);
		}

		/// 撮影した一枚を、同梱画像と同じ経路で描画側へ渡す。
		#[cfg(feature = "camera")]
		fn load_camera_image(
			&mut self,
			id: ruvo_platform::ImageId,
			frame: &ruvo_platform::CameraFrame,
		) {
			self.$requests
				.borrow_mut()
				.images
				.push(id, Ok(frame.into()));
		}

		/// 表示を開く依頼を、Engine の処理が終わるまで預かる。
		fn open_dialog(&mut self, request: ruvo_platform::DialogRequest) {
			self.$requests.borrow_mut().dialogs.push(request);
		}

		/// 開いた表示を閉じる。まだ預かっているだけなら、依頼を捨てる。
		fn close_dialog(&mut self, id: u32) {
			let mut requests = self.$requests.borrow_mut();

			requests.dialogs.retain(|request| request.id != id);
			requests.closed_dialogs.push(id);
		}
	};
}
