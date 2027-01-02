//! Engine が返るまでサービスの依頼を預かり、共有する処理と画面ごとの処理に振り分ける。

use ruvo_platform::ServiceRequest;

/// 画面の処理が終わるまで保持する依頼。取り消しは次の画面を開くより先に渡す。
#[derive(Default)]
pub struct Queue {
	requests: Vec<(u64, ServiceRequest)>,
	cancelled: Vec<u64>,
}

impl Queue {
	/// Engine への再入を避け、依頼を順に預かる。
	pub fn push(&mut self, token: u64, request: ServiceRequest) {
		self.requests.push((token, request));
	}

	/// まだ渡していない依頼は取り除き、開始済みの通信はその場で止める。
	pub fn cancel(&mut self, token: u64) {
		if let Some(at) = self.requests.iter().position(|(other, _)| *other == token) {
			self.requests.remove(at);
			return;
		}

		self.cancelled.push(token);
		crate::cancel(token);
	}

	/// ホストが Engine の借用を終えてから呼ぶ。画面を開く処理は再入することがある。
	pub fn apply(
		self,
		cancel_share: impl Fn(u64),
		cancel_picker: impl Fn(u64),
		start: impl Fn(u64, ServiceRequest),
	) {
		for &token in &self.cancelled {
			cancel_share(token);
		}

		for token in self.cancelled {
			cancel_picker(token);
		}

		for (token, request) in self.requests {
			start(token, request);
		}
	}
}

/// 共有クレートで機能が統合されても、呼び出し側が選んだ画面と関数だけを組み込む。
/// 画面を閉じる処理と開く処理は同期で呼ぶ。非同期の処理は画面を弱参照で借りる。
#[macro_export]
macro_rules! apply_services {
	($view:expr, $requests:ident) => {{
		let view = $view;

		$requests.services.apply(
			|_token| {
				#[cfg(feature = "share")]
				view.cancel_share(_token);
			},
			|_token| {
				#[cfg(feature = "picker")]
				view.cancel_picker(_token);
			},
			|token, request| {
				let reply = match request {
					#[cfg(feature = "share")]
					ruvo_platform::ServiceRequest::Share(content) => return view.open_share(token, &content),
					#[cfg(feature = "picker")]
					ruvo_platform::ServiceRequest::PickFile(kind) => return view.open_picker(token, kind),
					#[cfg(feature = "picker")]
					ruvo_platform::ServiceRequest::ExportFile { name, data } => {
						return view.open_export(token, &name, &data);
					}
					#[cfg(feature = "clipboard")]
					ruvo_platform::ServiceRequest::ReadClipboardText => super::clipboard::read_text(),
					#[cfg(feature = "clipboard")]
					ruvo_platform::ServiceRequest::ReadClipboardImage => super::clipboard::read_image(),
					#[cfg(feature = "clipboard")]
					ruvo_platform::ServiceRequest::WriteClipboardImage(data) => {
						super::clipboard::write_image(&data)
					}
					#[cfg(feature = "native")]
					ruvo_platform::ServiceRequest::Native(call) => {
						// 画面を開く途中で元のホストが破棄された場合は依頼ごと捨てる。
						if let Some(native) = $requests.native.upgrade() {
							view.start_native(native, token, call);
						}

						return;
					}
					other => match $crate::start(view, token, other, Self::service_result) {
						Ok(()) => return,
						Err(error) => Err(error),
					},
				};

				view.service_result(token, reply);
			},
		);
	}};
}

/// 呼び出し側のホストで有効な機能だけを調べ、端末の対応状況を反映する。
#[macro_export]
macro_rules! service_support {
	() => {
		ruvo_platform::ServiceSupport {
			network: cfg!(feature = "network"),
			share: cfg!(feature = "share"),
			picker: cfg!(feature = "picker"),
			clipboard: cfg!(feature = "clipboard"),
			websocket: cfg!(feature = "websocket"),
			#[cfg(feature = "secrets")]
			secrets: $crate::secrets::available(),
			#[cfg(not(feature = "secrets"))]
			secrets: false,
			#[cfg(feature = "biometrics")]
			biometrics: $crate::biometrics::available(),
			#[cfg(not(feature = "biometrics"))]
			biometrics: false,
			#[cfg(feature = "native")]
			native: ruvo_native_apple::modules(),
			#[cfg(not(feature = "native"))]
			native: &[],
		}
	};
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 未反映の依頼は外すだけで済む。開始済みの中止は次の依頼より先に反映する。
	#[test]
	fn cancelling_only_removes_the_matching_request() {
		let mut queue = Queue::default();

		for token in [1, 2, 3] {
			queue.push(token, ServiceRequest::ReadClipboardText);
		}

		queue.cancel(2);
		queue.cancel(4);
		let calls = std::cell::RefCell::new(Vec::new());

		queue.apply(
			|id| calls.borrow_mut().push(("share", id)),
			|id| calls.borrow_mut().push(("picker", id)),
			|id, _| calls.borrow_mut().push(("start", id)),
		);

		assert_eq!(
			calls.into_inner(),
			[("share", 4), ("picker", 4), ("start", 1), ("start", 3)]
		);
	}
}
