//! JavaScriptCore の公開 C API のうち、使うものだけの宣言。
//!
//! 主な機能
//! - JSBase.h、JSContextRef.h、JSObjectRef.h、JSStringRef.h、JSValueRef.h に対応する型と関数

use std::ffi::{c_int, c_void};
use std::ptr;

/// 実体を Rust から見ない型を定義する。
macro_rules! opaque {
	($($name:ident),*) => {$(
		/// JavaScriptCore が持つ値。ポインター越しにだけ使う。
		#[repr(C)]
		pub struct $name {
			_private: [u8; 0],
		}
	)*};
}

opaque!(Context, Value, Text);

/// 実行環境。`JSContextRef` と `JSGlobalContextRef` に対応する。
pub type ContextRef = *mut Context;
/// 値。`JSValueRef` と `JSObjectRef` に対応する。
pub type ValueRef = *mut Value;
/// JS から呼ばれる関数。`JSObjectCallAsFunctionCallback` に対応する。
pub type Callback = unsafe extern "C" fn(
	ContextRef,
	ValueRef,
	ValueRef,
	usize,
	*const ValueRef,
	*mut ValueRef,
) -> ValueRef;
/// UTF-16 の文字列。`JSStringRef` に対応する。
pub type TextRef = *mut Text;

// SAFETY: 宣言は JavaScriptCore の公開ヘッダーと一致させている。const の有無は呼び出しの形に
// 影響しない。
unsafe extern "C" {
	/// JS のグローバル実行環境を新規作成し、所有権を呼び出し元に渡す。
	pub fn JSGlobalContextCreate(class: *mut c_void) -> ContextRef;
	/// 所有している実行環境の参照を一つ解放する。
	pub fn JSGlobalContextRelease(context: ContextRef);
	/// 実行環境に属するグローバルオブジェクトを借りる。
	pub fn JSContextGetGlobalObject(context: ContextRef) -> ValueRef;
	/// 実行環境のガベージコレクションを要求する。
	pub fn JSGarbageCollect(context: ContextRef);

	/// スクリプトを評価し、失敗時は例外を出力先へ格納する。
	pub fn JSEvaluateScript(
		context: ContextRef,
		script: TextRef,
		this: ValueRef,
		source_url: TextRef,
		starting_line: c_int,
		exception: *mut ValueRef,
	) -> ValueRef;

	/// 指定した長さの UTF-16 列を複製して文字列を作る。
	pub fn JSStringCreateWithCharacters(characters: *const u16, length: usize) -> TextRef;
	/// 所有している文字列の参照を一つ解放する。
	pub fn JSStringRelease(text: TextRef);
	/// 文字列の UTF-16 コード単位数を返す。
	pub fn JSStringGetLength(text: TextRef) -> usize;
	/// 元の文字列が生きている間だけ有効な文字列バッファを借りる。
	pub fn JSStringGetCharactersPtr(text: TextRef) -> *const u16;

	/// 文字列を指定した実行環境の JS 値にする。
	pub fn JSValueMakeString(context: ContextRef, text: TextRef) -> ValueRef;
	/// JS 値がオブジェクトかを調べる。
	pub fn JSValueIsObject(context: ContextRef, value: ValueRef) -> bool;
	/// JS 値が文字列かを調べる。
	pub fn JSValueIsString(context: ContextRef, value: ValueRef) -> bool;
	/// JS 値が数値かを調べる。
	pub fn JSValueIsNumber(context: ContextRef, value: ValueRef) -> bool;
	/// JS 値を数値に変換し、変換に失敗したときは例外を返す。
	pub fn JSValueToNumber(context: ContextRef, value: ValueRef, exception: *mut ValueRef) -> f64;
	/// JS 値を文字列に変換し、呼び出し元が解放するコピーを返す。
	pub fn JSValueToStringCopy(
		context: ContextRef,
		value: ValueRef,
		exception: *mut ValueRef,
	) -> TextRef;

	/// `undefined` を返す。
	pub fn JSValueMakeUndefined(context: ContextRef) -> ValueRef;
	/// 呼ばれると `callback` を実行する関数を作る。
	pub fn JSObjectMakeFunctionWithCallback(
		context: ContextRef,
		name: TextRef,
		callback: Callback,
	) -> ValueRef;
	/// オブジェクトのプロパティを設定する。
	pub fn JSObjectSetProperty(
		context: ContextRef,
		object: ValueRef,
		name: TextRef,
		value: ValueRef,
		attributes: u32,
		exception: *mut ValueRef,
	);
	/// 指定されたオブジェクトが関数として呼び出せるかを調べる。
	pub fn JSObjectIsFunction(context: ContextRef, object: ValueRef) -> bool;
	/// オブジェクトのプロパティを取得し、取得時の例外も受け取る。
	pub fn JSObjectGetProperty(
		context: ContextRef,
		object: ValueRef,
		name: TextRef,
		exception: *mut ValueRef,
	) -> ValueRef;
	/// 引数配列を借りて関数を呼び出し、結果と例外を返す。
	pub fn JSObjectCallAsFunction(
		context: ContextRef,
		function: ValueRef,
		this: ValueRef,
		count: usize,
		arguments: *const ValueRef,
		exception: *mut ValueRef,
	) -> ValueRef;
}

/// 所有している文字列。破棄すると参照を返す。
pub struct OwnedText(TextRef);

impl OwnedText {
	/// 複製して作る。
	pub fn new(text: &str) -> Self {
		let units: Vec<u16> = text.encode_utf16().collect();

		// SAFETY: units は呼び出しの間だけ有効であればよく、内容は複製される。
		Self(unsafe { JSStringCreateWithCharacters(units.as_ptr(), units.len()) })
	}

	/// JavaScriptCore から受け取った所有権を引き継ぐ。null は `None`。
	///
	/// # Safety
	/// `text` は null か、呼び出し側が解放の責任を持つ有効な文字列であること。
	pub unsafe fn from_raw(text: TextRef) -> Option<Self> {
		// then_some では null でも値が作られ、破棄のときに null を解放してしまう。
		(!text.is_null()).then(|| Self(text))
	}

	/// JavaScriptCore に渡すポインターを返す。`self` より長く使わない。
	pub fn as_ptr(&self) -> TextRef {
		self.0
	}
}

impl std::fmt::Display for OwnedText {
	/// UTF-8 に直して書く。対になっていないサロゲートは U+FFFD にする。
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		// SAFETY: 文字列は self が所有しているので有効である。
		let (data, length) =
			unsafe { (JSStringGetCharactersPtr(self.0), JSStringGetLength(self.0)) };

		if data.is_null() || length == 0 {
			return Ok(());
		}

		// SAFETY: data は length 個の UTF-16 を指し、文字列は作成後に変化しない。
		let units = unsafe { std::slice::from_raw_parts(data, length) };

		f.write_str(&String::from_utf16_lossy(units))
	}
}

impl Drop for OwnedText {
	/// 参照を返す。
	fn drop(&mut self) {
		// SAFETY: 作成時に得た参照を、ここで一度だけ返す。
		unsafe { JSStringRelease(self.0) };
	}
}

/// 例外の受け取り先の初期値。
pub const NO_VALUE: ValueRef = ptr::null_mut();
