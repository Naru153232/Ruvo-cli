//! Objective-C のメソッドとブロックから戻る前に、Rust の巻き戻しを止める。

use std::cell::RefCell;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

thread_local! {
	/// 各ホストの画面は一つ。画面の弱参照だけを登録し、別スレッドでは UI に触らない。
	static RECOVER: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// メインスレッドで、現在の画面の描き直しと開発用の診断を登録する。
pub fn on_callback_failure(recover: impl Fn() + 'static) {
	RECOVER.with(|slot| slot.replace(Some(Box::new(recover))));
}

/// 借用は巻き戻しで必ず解け、失敗した処理の途中の値は呼び出し側に返さない。
/// 画面の整合性は改めて描き直して回復するため、内部可変性を含む引数もここでだけ許す。
fn attempt<R>(action: impl FnOnce() -> R) -> Option<R> {
	match catch_unwind(AssertUnwindSafe(action)) {
		Ok(value) => Some(value),
		Err(payload) => {
			// 通常の文字列以外は Drop でもう一度 panic し得る。境界を越えさせない。
			if !payload.is::<String>() && !payload.is::<&str>() {
				std::mem::forget(payload);
			}

			None
		}
	}
}

/// 診断中に OS が再入した場合も、診断を繰り返さない。記録には入力内容を載せない。
#[cold]
fn report() {
	let _ = writeln!(
		std::io::stderr(),
		"[error] Ruvo Apple host callback panicked"
	);

	let _ = RECOVER.try_with(|slot| {
		if let Ok(recover) = slot.try_borrow_mut()
			&& let Some(recover) = recover.as_ref()
		{
			attempt(recover);
		}
	});
}

/// OS の入口で処理を囲む。返す値を作れない場合に限り、無効なオブジェクトの返却を避ける。
pub fn callback_or<R>(action: impl FnOnce() -> R, fallback: impl FnOnce() -> R) -> R {
	attempt(action).unwrap_or_else(|| {
		report();
		attempt(fallback).unwrap_or_else(|| std::process::abort())
	})
}

/// 値を返さない通知、真偽値、任意のオブジェクトなど、既定値で失敗を伝えられる入口。
pub fn callback<R: Default>(action: impl FnOnce() -> R) -> R {
	callback_or(action, R::default)
}

/// objc2 に渡す宣言と所有規則を保ったまま、全メソッドの本体を境界で囲む。
/// 既定値を使えない型は、本体の先頭で `on_panic!(式);` を指定する。
#[macro_export]
macro_rules! guarded_class {
	(@body on_panic!($fallback:expr); $($body:tt)*) => {
		$crate::callback_or(|| { $($body)* }, || $fallback)
	};
	(@body $($body:tt)*) => {
		$crate::callback(|| { $($body)* })
	};
	(
		$(#[$($attr:tt)*])*
		$vis:vis struct $class:ident;
		$(
			$(#[$($impl_attr:tt)*])*
			$first:ident $second:ident $($protocol:ident for $target:ident)? {
				$(
					$(#[$($method_attr:tt)*])*
					fn $name:ident($($args:tt)*) $(-> $ret:ty)? { $($body:tt)* }
				)*
			}
		)*
	) => {
		::objc2::define_class!(
			$(#[$($attr)*])*
			$vis struct $class;
			$(
				$(#[$($impl_attr)*])*
				$first $second $($protocol for $target)? {
					$(
						$(#[$($method_attr)*])*
						fn $name($($args)*) $(-> $ret)? {
							$crate::guarded_class!(@body $($body)*)
						}
					)*
				}
			)*
		);
	};
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::cell::Cell;
	use std::rc::Rc;

	/// 戻り値の選択と、診断中の再入を確かめる。
	#[test]
	fn failure_during_recovery_does_not_recurse() {
		let reports = Rc::new(Cell::new(0));
		let count = reports.clone();

		on_callback_failure(move || {
			count.set(count.get() + 1);
			assert!(!callback::<bool>(|| panic!("診断中の失敗")));
		});

		assert_eq!(callback_or(|| panic!("入口で失敗"), || 7), 7);
		assert_eq!(reports.get(), 1);
		assert_eq!(callback(|| Some(1)), Some(1));
	}
}
