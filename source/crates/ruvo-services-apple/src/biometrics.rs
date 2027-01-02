//! Touch ID か Face ID で、画面の前の利用者が本人かを一度だけ確かめる。

use std::cell::OnceCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_local_authentication::{LAContext, LAError, LAPolicy};
use ruvo_host_apple::{callback, callback_or};
use ruvo_platform::{DeviceError, ServiceReply};

use crate::{Stop, post};

/// パスワードでの確認には切り替えない。
const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthenticationWithBiometrics;

/// 起動した時点で生体認証を使えるか。確認画面は出さない。
pub fn available() -> bool {
	thread_local! {
		/// 依頼のたびに OS へ問い合わせない。その後の変化は、確認するときの失敗で分かる。
		static READY: OnceCell<bool> = const { OnceCell::new() };
	}

	READY.with(|ready| {
		*ready.get_or_init(|| {
			// SAFETY: 引数のない初期化と、画面を出さない照会だけを行う。
			explained() && unsafe { LAContext::new().canEvaluatePolicy_error(POLICY) }.is_ok()
		})
	})
}

/// 説明のない iOS アプリが Face ID を使うと OS がアプリを終了させるため、先に確かめる。
fn explained() -> bool {
	!cfg!(target_os = "ios")
		|| NSBundle::mainBundle()
			.objectForInfoDictionaryKey(&NSString::from_str("NSFaceIDUsageDescription"))
			.is_some()
}

/// OS の確認画面を開き、閉じる手続きを返す。
pub(crate) fn start(id: u64, reason: &str) -> Result<Stop, DeviceError> {
	if !explained() {
		return Err(DeviceError::Unavailable);
	}

	// SAFETY: 引数のない初期化で、返った所有権だけを持つ。
	let context: Retained<LAContext> = unsafe { LAContext::new() };
	let block = RcBlock::new(move |success: Bool, error: *mut NSError| {
		// 結果を読めなくても、依頼には失敗を返す。
		let reply = callback_or(
			|| {
				// SAFETY: OS は、呼び出しの間だけ有効なオブジェクトか null を渡す。
				let code = unsafe { error.as_ref() }.map(|error| LAError(error.code()));

				if success.as_bool() {
					Ok(ServiceReply::Done)
				} else {
					Err(code.map_or(DeviceError::Io, convert))
				}
			},
			|| Err(DeviceError::Io),
		);

		callback(|| post(id, reply));
	});

	// SAFETY: block が別のスレッドへ持ち出すのは番号だけである。空の題名は、対応していない
	// パスワード入力のボタンを隠す。
	unsafe {
		context.setLocalizedFallbackTitle(Some(&NSString::from_str("")));
		context.evaluatePolicy_localizedReason_reply(POLICY, &NSString::from_str(reason), &block);
	}

	Ok(Box::new(move || {
		// SAFETY: 確認中なら閉じる。終わった後に呼んでも何も起こらない。
		unsafe { context.invalidate() };
	}))
}

/// OS の失敗を固定の種類に直す。
fn convert(error: LAError) -> DeviceError {
	match error {
		LAError::AuthenticationFailed | LAError::BiometryLockout => DeviceError::Denied,
		LAError::UserCancel
		| LAError::UserFallback
		| LAError::SystemCancel
		| LAError::AppCancel
		| LAError::InvalidContext => DeviceError::Cancelled,
		LAError::PasscodeNotSet
		| LAError::BiometryNotAvailable
		| LAError::BiometryNotEnrolled
		| LAError::NotInteractive => DeviceError::Unavailable,
		_ => DeviceError::Io,
	}
}
