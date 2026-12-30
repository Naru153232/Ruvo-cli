//! UIKit と AppKit から Core Location への一回分の依頼を、Engine の処理中だけ預かる。

/// ホスト側で location が有効なときにだけ Platform の処理を組み込む。
#[macro_export]
macro_rules! platform_location {
	($requests:ident) => {
		/// 目的の説明を持つアプリだけが対応する。
		fn supports_location(&self) -> bool {
			$crate::available()
		}

		/// 許可画面も測位も始めずに、今の許可状態だけを返す。
		fn location_permission(
			&self,
		) -> Result<ruvo_platform::LocationPermission, ruvo_platform::DeviceError> {
			$crate::permission()
		}

		/// Engine の処理後に始める。先の依頼は上書きしない。
		fn start_location(&mut self, token: u64) -> Result<(), ruvo_platform::DeviceError> {
			let mut requests = self.$requests.borrow_mut();

			if requests.location.is_some() {
				return Err(ruvo_platform::DeviceError::Busy);
			}

			requests.location = Some(token);
			Ok(())
		}

		/// 預かったままの依頼はその場で取り消し、開始済みの依頼だけを OS 側にも伝える。
		fn cancel_location(&mut self, token: u64) {
			let pending = self
				.$requests
				.borrow_mut()
				.location
				.take_if(|id| *id == token);

			if pending.is_none() {
				$crate::cancel(token);
			}
		}
	};
}

#[cfg(all(test, target_vendor = "apple"))]
mod tests {
	use std::cell::RefCell;

	#[derive(Default)]
	struct Requests {
		location: Option<u64>,
	}

	struct Host {
		requests: RefCell<Requests>,
	}

	impl Host {
		crate::platform_location!(requests);
	}

	/// 異なる番号の取り消しでは待機を維持し、該当する番号のときだけ次の依頼を受ける。
	#[test]
	fn cancels_only_the_queued_request() {
		let mut host = Host {
			requests: RefCell::default(),
		};
		// 照会の型だけを確認する。OS の許可や測位は求めない。
		let _ = (Host::supports_location, Host::location_permission);

		host.start_location(1).unwrap();
		host.cancel_location(2);
		assert_eq!(
			host.start_location(3),
			Err(ruvo_platform::DeviceError::Busy)
		);
		host.cancel_location(1);
		host.start_location(3).unwrap();
		assert_eq!(host.requests.take().location, Some(3));
	}
}
