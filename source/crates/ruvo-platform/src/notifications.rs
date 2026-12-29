//! 通知と許可画面の非同期操作。ホストは OS の完了を受けてから Engine に番号と結果を返す。

use std::sync::Weak;

/// 端末内の通知だけを扱う。投稿する前にホストでも許可状態を確認する。
#[derive(Debug, PartialEq, Eq)]
pub enum NotificationAction {
	Query,
	Request,
	Show {
		title: String,
		body: String,
	},
	/// 識別子、押したときのリンク、バッジ、日時を指定して投稿か予約をする。
	Post(Notice),
	/// 識別子の通知を、予約と表示済みの両方から消す。`None` はこのアプリの全件。
	Cancel(Option<String>),
	/// アプリのアイコンのバッジを変える。0 で消す。
	Badge(u32),
}

/// 投稿か予約をする通知。値は Engine で検査済み。
#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
	/// アプリが付けた識別子。同じ識別子の通知を置き換える。`None` は即時通知の共通の枠。
	pub id: Option<String>,
	pub title: String,
	pub body: String,
	/// 押したときに開くリンク。ホストはリンク起動と同じ経路で Engine に渡す。
	pub link: Option<String>,
	/// 表示と同時に変えるバッジの数。
	pub badge: Option<u32>,
	/// 表示する UNIX 時刻 (ミリ秒)。`None` か過去なら、すぐに出す。
	pub at: Option<u64>,
}

/// 許可状態の返答と、OS が投稿、予約、取り消し、バッジの変更を受け付けたことを区別する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationOutcome {
	Prompt,
	Granted,
	Denied,
	Posted,
}

/// ホストから JS の入力 ID を直接使わず、Engine が生成した番号を照合する。
#[derive(Debug)]
pub struct NotificationRequest {
	pub token: u64,
	pub action: NotificationAction,
	/// 中止やアプリ終了で所有者が消えた場合、未着手の表示を止める。OS の回答は撤回しない。
	pub owner: Weak<()>,
}
