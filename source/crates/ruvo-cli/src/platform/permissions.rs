//! 権限を使う SDK のモジュールと、Apple の Info.plist に書く利用目的の説明の対応。
//!
//! 文は既定の日本語で、`ruvo.config.ts` の `permissions.messages` で置き換えられる。
//! Android の権限は android/mod.rs がマニフェストに書く。Windows と Linux の配布版は
//! 申告のいらない実行ファイルなので、書くものがない。

use crate::package::CompiledApp;

/// Face ID の利用目的を書く項目。
pub(super) const FACE_ID: &str = "NSFaceIDUsageDescription";

/// iOS で位置の利用目的を書く項目。開発用アプリには最初から入れてある。
pub(super) const LOCATION_IOS: &str = "NSLocationWhenInUseUsageDescription";

/// 設定に書いた説明を、Info.plist の項目名と組にする。開発用のアプリの説明を置き換える。
pub(crate) fn overrides(
	custom: &crate::config::Messages,
	macos: bool,
) -> Vec<(&'static str, &str)> {
	let location = if macos {
		"NSLocationUsageDescription"
	} else {
		LOCATION_IOS
	};

	[
		("NSCameraUsageDescription", &custom.camera),
		(location, &custom.location),
		(FACE_ID, &custom.face_id),
		("NSContactsUsageDescription", &custom.contacts),
		("NSCalendarsUsageDescription", &custom.calendar),
		("NSCalendarsFullAccessUsageDescription", &custom.calendar),
		(
			"NSCalendarsWriteOnlyAccessUsageDescription",
			&custom.calendar,
		),
		("NSRemindersUsageDescription", &custom.reminders),
		("NSRemindersFullAccessUsageDescription", &custom.reminders),
		("NSPhotoLibraryUsageDescription", &custom.photos),
		("NSPhotoLibraryAddUsageDescription", &custom.photos_add),
		("NSMotionUsageDescription", &custom.motion),
	]
	.into_iter()
	.filter_map(|(key, text)| text.as_deref().map(|text| (key, text)))
	.collect()
}

/// アプリが使う機能の分だけ、項目名と説明の組を返す。
pub(super) fn apple(data: &CompiledApp, macos: bool) -> Vec<(&'static str, String)> {
	let custom = data.messages;
	let mut values = Vec::new();
	let mut add = |key: &'static str, text: &Option<String>, default: &str| {
		values.push((key, text.clone().unwrap_or_else(|| default.to_owned())));
	};

	// macOS の Touch ID は、利用目的の文がいらない。
	if data.biometrics && !macos {
		add(
			FACE_ID,
			&custom.face_id,
			"操作したときに、本人かどうかを一度だけ確認します。",
		);
	}

	// 写真は iOS と macOS の両方で、利用目的の説明がいる。
	if data.native.photos {
		add(
			"NSPhotoLibraryUsageDescription",
			&custom.photos,
			"写真を選んだり、保存したりするために使います。",
		);
		add(
			"NSPhotoLibraryAddUsageDescription",
			&custom.photos_add,
			"作った画像を写真に保存するために使います。",
		);
	}

	// 以下の OS 固有の機能は、今は iOS だけにある。
	if !macos && data.native.contacts {
		add(
			"NSContactsUsageDescription",
			&custom.contacts,
			"連絡先を選んだり、保存したりするために使います。",
		);
	}

	if !macos && data.native.calendar {
		let event = "予定の確認と追加のために、カレンダーを使います。";
		let reminder = "リマインダーの確認と追加のために使います。";

		add("NSCalendarsUsageDescription", &custom.calendar, event);
		add(
			"NSCalendarsFullAccessUsageDescription",
			&custom.calendar,
			event,
		);
		add(
			"NSCalendarsWriteOnlyAccessUsageDescription",
			&custom.calendar,
			event,
		);
		add("NSRemindersUsageDescription", &custom.reminders, reminder);
		add(
			"NSRemindersFullAccessUsageDescription",
			&custom.reminders,
			reminder,
		);
	}

	if !macos && data.native.motion {
		add(
			"NSMotionUsageDescription",
			&custom.motion,
			"歩数や動きを表示するために使います。",
		);
	}

	if data.camera {
		add(
			"NSCameraUsageDescription",
			&custom.camera,
			"ボタンを押したときに写真を一枚撮り、画面に表示します。",
		);
	}

	if data.location {
		let key = if macos {
			"NSLocationUsageDescription"
		} else {
			LOCATION_IOS
		};

		add(
			key,
			&custom.location,
			"操作したときに、おおよその位置を一度だけ確認します。",
		);
	}

	values
}
