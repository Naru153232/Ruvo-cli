//! JavaScriptCore を [`ruvo_platform::JsEngine`] につなぐ。
//!
//! 主な機能
//! - スクリプトの評価と、共通の JS が用意した関数の呼び出し
//! - JS の例外から、内容と発生位置を取り出す
//!
//! OS に付属する JavaScriptCore の公開 C API だけを使う。macOS と iOS のホストが共用する。
//! Linux でも `gtk` を付ければ、WebKitGTK 版を使って同じテストを動かせる。

#![cfg(any(target_vendor = "apple", feature = "gtk"))]

use ruvo_platform::msg;

mod ffi;

use std::cell::Cell;
use std::ptr;

use ffi::{ContextRef, NO_VALUE, OwnedText, ValueRef};
use ruvo_platform::{JsEngine, ScriptError};

thread_local! {
	/// 計測の行の届け先。開発版のホストだけが指定する。
	static TRACE: Cell<Option<fn(&str)>> = const { Cell::new(None) };
}

/// この後に作る実行環境に、呼んだ時点で `sink` に届く `__ruvoTrace` を置く。
pub fn set_trace(sink: fn(&str)) {
	TRACE.set(Some(sink));
}

/// `__ruvoTrace` の本体。文字列の引数を一つ受け取る。
///
/// # Safety
/// JavaScriptCore が、有効な実行環境と `count` 個の引数を渡して呼ぶ。
unsafe extern "C" fn traced(
	context: ContextRef,
	_function: ValueRef,
	_this: ValueRef,
	count: usize,
	arguments: *const ValueRef,
	_exception: *mut ValueRef,
) -> ValueRef {
	if count > 0
		&& let Some(sink) = TRACE.get()
	{
		// SAFETY: count が 1 以上なので先頭を読める。値はこの呼び出しの間有効である。
		// 文字列と確かめてから複製するので、変換で JS は動かない。
		let text = unsafe {
			let value = *arguments;

			ffi::JSValueIsString(context, value)
				.then(|| ffi::JSValueToStringCopy(context, value, ptr::null_mut()))
				.and_then(|text| OwnedText::from_raw(text))
		};

		if let Some(text) = text {
			let line = text.to_string();

			// C の呼び出し元へ panic を伝えない。
			let _ = std::panic::catch_unwind(|| sink(&line));
		}
	}

	// SAFETY: context は呼び出しの間有効である。
	unsafe { ffi::JSValueMakeUndefined(context) }
}

/// JS の実行環境。
///
/// 生ポインターを持つので Send でも Sync でもない。作ったスレッドだけで使われる。
pub struct JscEngine {
	context: ContextRef,
}

impl JscEngine {
	/// 他と共有しない、新しい実行環境を作る。
	pub fn new() -> Result<Self, ScriptError> {
		// SAFETY: null を渡すと、標準のグローバルを持つ実行環境が作られる。
		let context = unsafe { ffi::JSGlobalContextCreate(ptr::null_mut()) };

		if context.is_null() {
			return Err(message(msg!("js.context")));
		}

		let engine = Self { context };

		if TRACE.get().is_some() {
			engine.install_trace();
		}

		Ok(engine)
	}

	/// グローバルに `__ruvoTrace` を置く。
	fn install_trace(&self) {
		let name = OwnedText::new("__ruvoTrace");

		// SAFETY: context は有効で、name は呼び出しの間有効である。作った関数はすぐ
		// グローバルに持たせるので、GC で消えない。
		unsafe {
			let function =
				ffi::JSObjectMakeFunctionWithCallback(self.context, name.as_ptr(), traced);

			ffi::JSObjectSetProperty(
				self.context,
				ffi::JSContextGetGlobalObject(self.context),
				name.as_ptr(),
				function,
				0,
				ptr::null_mut(),
			);
		}
	}

	/// JavaScriptCore を呼び、例外があればその値を `Err` で返す。
	///
	/// 返る値はどちらもこの実行環境のもので、スタックにある間は GC されない。
	fn run(&self, action: impl FnOnce(*mut ValueRef) -> ValueRef) -> Result<ValueRef, ValueRef> {
		let mut exception = NO_VALUE;
		let value = action(&mut exception);

		if exception.is_null() {
			Ok(value)
		} else {
			Err(exception)
		}
	}

	/// プロパティを読む。読む途中で例外が起きたら、その値を `Err` で返す。
	fn property(&self, object: ValueRef, name: &str) -> Result<ValueRef, ValueRef> {
		let name = OwnedText::new(name);

		// SAFETY: object はこの実行環境のオブジェクトで、name は呼び出しの間有効である。
		self.run(|exception| unsafe {
			ffi::JSObjectGetProperty(self.context, object, name.as_ptr(), exception)
		})
	}

	/// 値がオブジェクトかを返す。
	fn is_object(&self, value: ValueRef) -> bool {
		// SAFETY: null でなければ、この実行環境の値である。
		!value.is_null() && unsafe { ffi::JSValueIsObject(self.context, value) }
	}

	/// 文字列に直す。`toString` が例外を投げた場合などは `None`。
	fn text(&self, value: ValueRef) -> Option<String> {
		let mut exception = NO_VALUE;
		// SAFETY: value はこの実行環境の値で、返る文字列の所有権は呼び出し側に移る。
		let text = unsafe {
			OwnedText::from_raw(ffi::JSValueToStringCopy(
				self.context,
				value,
				&mut exception,
			))
		};

		text.filter(|_| exception.is_null())
			.map(|text| text.to_string())
	}

	/// 1 以上の整数のプロパティを読む。なければ `None`。
	fn position(&self, object: ValueRef, name: &str) -> Option<u32> {
		let value = self.property(object, name).ok()?;
		// SAFETY: 取り出した値はこの実行環境のものである。数値だけを変換するので JS は動かない。
		let number = unsafe {
			if !ffi::JSValueIsNumber(self.context, value) {
				return None;
			}

			ffi::JSValueToNumber(self.context, value, ptr::null_mut())
		};

		(number >= 1.0).then_some(number as u32)
	}

	/// 例外の値を、内容と発生位置に直す。`name` は、場所の名前が得られないときに使う。
	fn script_error(&self, exception: ValueRef, name: Option<&str>) -> ScriptError {
		let mut error = message(
			self.text(exception)
				.filter(|text| !text.is_empty())
				.unwrap_or_else(|| msg!("js.unreadable").into()),
		);

		if self.is_object(exception) {
			error.line = self.position(exception, "line");
			error.column = self.position(exception, "column");
			error.module = self
				.property(exception, "sourceURL")
				.ok()
				// SAFETY: 取り出した値はこの実行環境のものである。
				.filter(|value| unsafe { ffi::JSValueIsString(self.context, *value) })
				.and_then(|value| self.text(value))
				.filter(|text| !text.is_empty());
		}

		error.module = error.module.or_else(|| name.map(str::to_owned));
		error
	}
}

impl JsEngine for JscEngine {
	/// グローバルで評価する。
	fn eval(&mut self, name: &str, source: &str) -> Result<(), ScriptError> {
		let (script, url) = (OwnedText::new(source), OwnedText::new(name));

		// SAFETY: 文字列は呼び出しの間有効である。this の null はグローバルを表す。
		self.run(|exception| unsafe {
			ffi::JSEvaluateScript(
				self.context,
				script.as_ptr(),
				NO_VALUE,
				url.as_ptr(),
				1,
				exception,
			)
		})
		.map(|_| ())
		.map_err(|exception| self.script_error(exception, Some(name)))
	}

	/// `__ruvoHost` の関数を呼ぶ。文字列以外が返ったら空の文字列にする。
	///
	/// JavaScriptCore は、最も外側の呼び出しから戻るときに Promise の続きを進める。
	fn call(&mut self, function: &str, argument: &str) -> Result<String, ScriptError> {
		let fail = |exception| self.script_error(exception, None);
		// SAFETY: context は有効で、グローバルは context と同じだけ生きる。
		let global = unsafe { ffi::JSContextGetGlobalObject(self.context) };
		let host = self.property(global, "__ruvoHost").map_err(fail)?;

		if !self.is_object(host) {
			return Err(message(msg!("js.host_missing")));
		}

		let callee = self.property(host, function).map_err(fail)?;

		// SAFETY: オブジェクトと確かめた、この実行環境の値を渡している。
		if !self.is_object(callee) || !unsafe { ffi::JSObjectIsFunction(self.context, callee) } {
			return Err(message(msg!("js.not_function", function)));
		}

		let argument = OwnedText::new(argument);
		// SAFETY: 文字列の内容は値が参照を持つため、argument を破棄した後も有効である。
		let arguments = [unsafe { ffi::JSValueMakeString(self.context, argument.as_ptr()) }];
		// SAFETY: どの値もこの実行環境のもので、arguments の長さは渡した個数と一致する。
		let result = self
			.run(|exception| unsafe {
				ffi::JSObjectCallAsFunction(
					self.context,
					callee,
					host,
					arguments.len(),
					arguments.as_ptr(),
					exception,
				)
			})
			.map_err(fail)?;

		// SAFETY: 例外がなければ、この実行環境の値が返る。
		if !unsafe { ffi::JSValueIsString(self.context, result) } {
			return Ok(String::new());
		}

		Ok(self.text(result).unwrap_or_default())
	}

	/// 不要なオブジェクトの回収を頼む。回収の時期は JavaScriptCore が決める。
	fn collect_garbage(&mut self) {
		// SAFETY: context は有効である。
		unsafe { ffi::JSGarbageCollect(self.context) };
	}
}

impl Drop for JscEngine {
	/// 実行環境を破棄する。
	fn drop(&mut self) {
		// SAFETY: 作成時に得た参照を、ここで一度だけ返す。値は外へ出していない。
		unsafe { ffi::JSGlobalContextRelease(self.context) };
	}
}

/// 位置のないエラーを作る。
fn message(text: impl Into<String>) -> ScriptError {
	ScriptError {
		message: text.into(),
		..ScriptError::default()
	}
}
