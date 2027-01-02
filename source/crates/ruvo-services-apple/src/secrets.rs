//! キーチェーンに小さな秘密を置く。
//!
//! 主な機能
//! - アプリごとの保存先での、一件ずつの読み取り、保存、削除
//! - 依頼した順番どおりの、メインスレッド以外での実行
//!
//! macOS のキーチェーンは利用者への確認を待つことがあるため、画面のスレッドでは呼ばない。

use std::ptr::NonNull;
use std::sync::OnceLock;

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
	SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate, errSecAuthFailed,
	errSecInteractionNotAllowed, errSecItemNotFound, errSecSuccess, errSecUserCanceled,
	kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword, kSecMatchLimit,
	kSecMatchLimitOne, kSecReturnData, kSecValueData,
};
#[cfg(target_os = "ios")]
use objc2_security::{kSecAttrAccessible, kSecAttrAccessibleWhenUnlockedThisDeviceOnly};
use ruvo_host_apple::{callback, callback_or};
use ruvo_platform::{DeviceError, SecretOp, ServiceReply};

use crate::{Reply, post};

/// キーチェーンに渡す項目の組。
type Items = CFDictionary<CFString, CFType>;

/// 署名に必要な権限がないときの番号。バインディングに定数がない。
const MISSING_ENTITLEMENT: i32 = -34018;

/// 保存先の名前を返す。開発時はプロジェクトごとに分け、分けられなければ使わない。
fn service() -> Option<String> {
	let id = objc2_foundation::NSBundle::mainBundle().bundleIdentifier()?;

	#[cfg(feature = "development")]
	{
		let scope = std::env::var(ruvo_protocol::STORAGE_SCOPE_ENV).ok()?;

		(!scope.is_empty()).then(|| format!("{id}.{scope}"))
	}
	#[cfg(not(feature = "development"))]
	Some(id.to_string())
}

/// 保存先を決められるか。キーチェーンは開かない。
pub fn available() -> bool {
	service().is_some()
}

/// 直列のキューで一件を処理する。
pub(crate) fn start(id: u64, op: SecretOp) -> Result<(), DeviceError> {
	static QUEUE: OnceLock<DispatchRetained<DispatchQueue>> = OnceLock::new();

	let service = service().ok_or(DeviceError::Unavailable)?;
	let queue =
		QUEUE.get_or_init(|| DispatchQueue::new("dev.ruvo.secrets", DispatchQueueAttr::SERIAL));

	queue.exec_async(move || {
		// 操作の途中で失敗しても依頼には応答し、後の依頼のためにキューを動かし続ける。
		let reply = callback_or(|| run(&service, &op), || Err(DeviceError::Io));

		callback(|| post(id, reply));
	});
	Ok(())
}

/// 操作を一つ行う。
// Security framework の定数名をそのままパターンに使う。
#[allow(non_upper_case_globals)]
fn run(service: &str, op: &SecretOp) -> Reply {
	match op {
		SecretOp::Get(key) => read(service, key).map(ServiceReply::Secret),
		SecretOp::Set(key, value) => write(service, key, value).map(|()| ServiceReply::Done),
		SecretOp::Remove(key) => {
			// SAFETY: query が、キーの求める型の値だけを並べている。
			let status = unsafe { SecItemDelete(query(service, key, &[], &[]).as_opaque()) };

			match status {
				errSecItemNotFound => Ok(ServiceReply::Done),
				_ => check(status).map(|()| ServiceReply::Done),
			}
		}
	}
}

/// 値を読む。登録がなければ None。
fn read(service: &str, key: &str) -> Result<Option<String>, DeviceError> {
	// SAFETY: 定数の参照は OS が用意し、変更されない。
	let query = unsafe {
		query(
			service,
			key,
			&[kSecReturnData, kSecMatchLimit],
			&[CFBoolean::new(true), kSecMatchLimitOne],
		)
	};
	let mut found: *const CFType = std::ptr::null();
	// SAFETY: query の値の型は正しく、結果の置き場は呼び出しの間有効である。
	let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut found) };

	if status == errSecItemNotFound {
		return Ok(None);
	}

	check(status)?;
	let found = NonNull::new(found.cast_mut()).ok_or(DeviceError::Corrupt)?;
	// SAFETY: 成功した Copy 関数は、呼び出し側が所有する参照を一つ返す。
	let found = unsafe { CFRetained::from_raw(found) };
	let data = found
		.downcast::<CFData>()
		.map_err(|_| DeviceError::Corrupt)?;

	String::from_utf8(data.to_vec())
		.map(Some)
		.map_err(|_| DeviceError::Corrupt)
}

/// 値を差し替え、登録がなければ追加する。
fn write(service: &str, key: &str, value: &str) -> Result<(), DeviceError> {
	let data = CFData::from_bytes(value.as_bytes());
	// SAFETY: 定数の参照は OS が用意し、変更されない。
	#[cfg_attr(not(target_os = "ios"), allow(unused_mut))]
	let mut names: Vec<&CFString> = unsafe { vec![kSecValueData] };
	#[cfg_attr(not(target_os = "ios"), allow(unused_mut))]
	let mut values: Vec<&CFType> = vec![&data];

	// ロック中は読めず、ほかの端末やバックアップの復元先にも移らないようにする。
	#[cfg(target_os = "ios")]
	// SAFETY: 同上。
	unsafe {
		names.push(kSecAttrAccessible);
		values.push(kSecAttrAccessibleWhenUnlockedThisDeviceOnly);
	}

	let changes = Items::from_slices(&names, &values);
	// SAFETY: どちらの組も、キーの求める型の値だけを並べている。
	let status = unsafe {
		SecItemUpdate(
			query(service, key, &[], &[]).as_opaque(),
			changes.as_opaque(),
		)
	};

	if status != errSecItemNotFound {
		return check(status);
	}

	let item = query(service, key, &names, &values);

	// SAFETY: 値の型は正しい。追加した項目は受け取らないので、結果の置き場は空にする。
	check(unsafe { SecItemAdd(item.as_opaque(), std::ptr::null_mut()) })
}

/// 一件を特定する条件に、操作ごとの項目を足す。
fn query(service: &str, key: &str, names: &[&CFString], values: &[&CFType]) -> CFRetained<Items> {
	let service = CFString::from_str(service);
	let key = CFString::from_str(key);
	// SAFETY: 定数の参照は OS が用意し、変更されない。
	let mut all_names = unsafe { vec![kSecClass, kSecAttrService, kSecAttrAccount] };
	// SAFETY: 同上。
	let mut all_values: Vec<&CFType> = unsafe { vec![kSecClassGenericPassword, &service, &key] };

	all_names.extend(names);
	all_values.extend(values);
	Items::from_slices(&all_names, &all_values)
}

/// OS の番号を固定の種類に直す。
// Security framework の定数名をそのままパターンに使う。
#[allow(non_upper_case_globals)]
fn check(status: i32) -> Result<(), DeviceError> {
	match status {
		errSecSuccess => Ok(()),
		errSecInteractionNotAllowed | errSecAuthFailed | errSecUserCanceled => {
			Err(DeviceError::Denied)
		}
		MISSING_ENTITLEMENT => Err(DeviceError::Unavailable),
		_ => Err(DeviceError::Io),
	}
}
