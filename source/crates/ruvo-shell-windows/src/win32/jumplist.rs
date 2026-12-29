//! タスクバーのアイコンを右クリックしたときに出る、ジャンプリストの項目。

use ruvo_platform::DeviceError;
use serde_json::Value;
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
	DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use super::features::text;

/// 一度に登録できる項目の数。
const MAX_TASKS: usize = 8;

/// 検査済みの項目。
struct Task {
	title: String,
	args: String,
	description: String,
}

/// 引数を読む。引用符で1つの引数にするので、引用符と末尾の `\` は受け付けない。
fn read(args: &Value) -> Result<Vec<Task>, DeviceError> {
	let list = args
		.get("tasks")
		.and_then(Value::as_array)
		.filter(|list| list.len() <= MAX_TASKS)
		.ok_or(DeviceError::Invalid)?;

	list.iter()
		.map(|item| {
			let argument = text(item, "args", 256)?;

			if argument.contains('"') || argument.ends_with('\\') {
				return Err(DeviceError::Invalid);
			}

			let title = text(item, "title", 128)?.to_owned();
			let description = item
				.get("description")
				.and_then(Value::as_str)
				.map_or_else(
					|| Ok(title.clone()),
					|_| text(item, "description", 256).map(str::to_owned),
				)?;

			Ok(Task {
				args: format!("\"{argument}\""),
				title,
				description,
			})
		})
		.collect()
}

/// 項目を丸ごと置き換える。空なら消す。
fn replace(tasks: &[Task]) -> windows::core::Result<()> {
	let path = std::env::current_exe().map_err(|_| windows::core::Error::from_thread())?;
	let path = HSTRING::from(path.as_os_str());

	// SAFETY: COM はメインスレッドで初期化済みである。作った部品はこの中だけで使い、
	// 渡す文字列と値は呼び出しの間有効である。
	unsafe {
		let list: ICustomDestinationList =
			CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;

		if tasks.is_empty() {
			return list.DeleteList(PCWSTR::null());
		}

		let mut slots = 0;
		let _removed: IObjectArray = list.BeginList(&mut slots)?;
		let collection: IObjectCollection =
			CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;

		for task in tasks {
			let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;

			link.SetPath(&path)?;
			link.SetArguments(&HSTRING::from(task.args.as_str()))?;
			link.SetDescription(&HSTRING::from(task.description.as_str()))?;

			let store: IPropertyStore = link.cast()?;

			store.SetValue(&PKEY_Title, &PROPVARIANT::from(task.title.as_str()))?;
			store.Commit()?;
			collection.AddObject(&link)?;
		}

		list.AddUserTasks(&collection)?;
		list.CommitList()
	}
}

/// `setJumpList` を実行する。
pub fn set(args: &Value) -> Result<(), DeviceError> {
	let tasks = read(args)?;

	replace(&tasks).map_err(|_| DeviceError::Io)
}
