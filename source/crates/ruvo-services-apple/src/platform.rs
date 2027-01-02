//! サービスの開始と中止。機能の一覧はホスト固有のモジュールを含むので各 OS が返す。

/// ホストで services が有効な場合だけ Platform の実装に加える。
#[macro_export]
macro_rules! platform_services {
	($requests:ident) => {
		/// ほかの依頼と同じように一度預かり、Engine の処理が終わってから始める。
		fn start_service(
			&mut self,
			token: u64,
			request: ruvo_platform::ServiceRequest,
		) -> Result<(), ruvo_platform::DeviceError> {
			self.$requests.borrow_mut().services.push(token, request);
			Ok(())
		}

		/// 預かったままの依頼を捨て、始めた処理も止める。
		fn cancel_service(&mut self, token: u64) {
			self.$requests.borrow_mut().services.cancel(token);

			#[cfg(feature = "native")]
			ruvo_native_apple::cancel(token);
		}
	};
}
