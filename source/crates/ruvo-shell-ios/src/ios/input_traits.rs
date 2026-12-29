//! 欄の種類とアプリの希望から、UIKit に伝えるキーボードの設定を選ぶ。
//!
//! アプリの指定がない項目は、欄の種類に合わせて決める。

use objc2::Message;
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_ui_kit::*;
use ruvo_platform::{AutoFill, Capitalize, EnterKey, TextInput, TextInputKind};

/// 確定キーの表示を選ぶ。UIKit にない「前へ」は、通常の表示にする。
pub fn return_key(input: TextInput) -> UIReturnKeyType {
	match input.hints.enter_key {
		Some(EnterKey::Done) => UIReturnKeyType::Done,
		Some(EnterKey::Go) => UIReturnKeyType::Go,
		Some(EnterKey::Next) => UIReturnKeyType::Next,
		Some(EnterKey::Search) => UIReturnKeyType::Search,
		Some(EnterKey::Send) => UIReturnKeyType::Send,
		Some(EnterKey::Enter | EnterKey::Previous) => UIReturnKeyType::Default,
		None if input.kind == TextInputKind::Search => UIReturnKeyType::Search,
		None => UIReturnKeyType::Default,
	}
}

/// 大文字にする所を選ぶ。文章以外では、指定がなければ何もしない。
pub fn capitalization(input: TextInput) -> UITextAutocapitalizationType {
	match input.hints.capitalize {
		Some(Capitalize::None) => UITextAutocapitalizationType::None,
		Some(Capitalize::Sentences) => UITextAutocapitalizationType::Sentences,
		Some(Capitalize::Words) => UITextAutocapitalizationType::Words,
		Some(Capitalize::Characters) => UITextAutocapitalizationType::AllCharacters,
		None if input.kind == TextInputKind::Text => UITextAutocapitalizationType::Sentences,
		None => UITextAutocapitalizationType::None,
	}
}

/// 自動修正の有無を選ぶ。住所を表す欄では、指定がなければ直さない。
pub fn autocorrection(input: TextInput) -> UITextAutocorrectionType {
	let is_address = matches!(input.kind, TextInputKind::Email | TextInputKind::Url);

	match input.hints.autocorrect {
		Some(true) => UITextAutocorrectionType::Yes,
		Some(false) => UITextAutocorrectionType::No,
		None if is_address => UITextAutocorrectionType::No,
		None => UITextAutocorrectionType::Default,
	}
}

/// 自動入力の種類を選ぶ。指定がなければ `None` を返し、OS の判断に任せる。
pub fn content_type(input: TextInput) -> Option<Retained<NSString>> {
	let fill = input.hints.fill?;
	// SAFETY: どの定数の参照も UIKit が用意し、変更されない。すべて iOS 15 より前からある。
	let name = unsafe {
		match fill {
			// 空の種類は、どの自動入力にも当てはまらない。
			AutoFill::Off => return Some(NSString::new()),
			AutoFill::Username => UITextContentTypeUsername,
			AutoFill::CurrentPassword => UITextContentTypePassword,
			AutoFill::NewPassword => UITextContentTypeNewPassword,
			AutoFill::OneTimeCode => UITextContentTypeOneTimeCode,
			AutoFill::Name => UITextContentTypeName,
			AutoFill::GivenName => UITextContentTypeGivenName,
			AutoFill::FamilyName => UITextContentTypeFamilyName,
			AutoFill::Email => UITextContentTypeEmailAddress,
			AutoFill::Phone => UITextContentTypeTelephoneNumber,
			AutoFill::Url => UITextContentTypeURL,
			AutoFill::Organization => UITextContentTypeOrganizationName,
			AutoFill::StreetAddress => UITextContentTypeFullStreetAddress,
			AutoFill::Region => UITextContentTypeAddressState,
			AutoFill::City => UITextContentTypeAddressCity,
			AutoFill::PostalCode => UITextContentTypePostalCode,
			AutoFill::Country => UITextContentTypeCountryName,
			AutoFill::CardNumber => UITextContentTypeCreditCardNumber,
		}
	};

	Some(name.retain())
}
