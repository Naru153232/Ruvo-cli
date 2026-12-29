//! 表示データの保存と、描き直しの依頼。

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use objc2_foundation::{NSArray, NSBundle, NSString};
use ruvo_platform::DeviceError;

/// CLI が Info.plist に書く、ウィジェットの名前の一覧。
const NAMES_KEY: &str = "RuvoWidgets";
/// 実機向けの配布版で、CLI が Info.plist に書く App Group の名前。
#[cfg(target_os = "ios")]
const GROUP_KEY: &str = "RuvoAppGroup";
/// アプリごとの保存先をまとめるフォルダー。
const FOLDER: &str = "Library/Application Support/dev.ruvo.widgets";
/// 参照する記号を、開いた時点ですべて解決する。
const RTLD_NOW: c_int = 2;

/// ウィジェットの名前を受け取り、WidgetKit に描き直しを頼む関数。
type Reload = unsafe extern "C" fn(*const c_char);

// SAFETY: どちらも dlfcn.h の宣言と同じ形。
unsafe extern "C" {
	fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
	fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// このアプリのウィジェット。メインスレッドで使う。
pub struct Widgets {
	names: Vec<String>,
	folder: PathBuf,
	reload: Reload,
}

impl Widgets {
	/// ウィジェットを持つアプリで、OS も対応していれば窓口を作る。
	pub fn new() -> Option<Self> {
		// 拡張機能は SwiftUI の Layout を使うので、それより古い OS には表示されない。
		if !objc2::available!(ios = 16.0, macos = 13.0, ..) {
			return None;
		}

		let bundle = NSBundle::mainBundle();
		let names = names(&bundle);

		if names.is_empty() {
			return None;
		}

		let id = bundle.bundleIdentifier()?.to_string();
		let library = PathBuf::from(bundle.privateFrameworksPath()?.to_string());

		Some(Self {
			names,
			folder: home()?.join(FOLDER).join(id),
			// 実機向けの配布版では framework に入る。
			reload: load(&library.join("RuvoWidgets.framework/RuvoWidgets"))
				.or_else(|| load(&library.join("libRuvoWidgets.dylib")))?,
		})
	}

	/// 表示データを保存してから描き直しを頼む。まだ置かれていなくても保存は行う。
	pub fn update(&self, name: &str, content: &str) -> Result<(), DeviceError> {
		if !self.names.iter().any(|known| known == name) {
			return Err(DeviceError::Invalid);
		}

		let kind = CString::new(name).map_err(|_| DeviceError::Invalid)?;

		save(&self.folder, name, content).map_err(|_| DeviceError::Io)?;
		// SAFETY: 引数は NUL で終わり、呼び出しの間だけ使われる。関数は開いたままの
		// ライブラリの中にあり、メインスレッドから呼んでいる。
		unsafe { (self.reload)(kind.as_ptr()) };
		Ok(())
	}
}

/// 拡張機能が書きかけの内容を読まないよう、別の名前で書いてから入れ替える。
fn save(folder: &Path, name: &str, content: &str) -> std::io::Result<()> {
	let draft = folder.join(format!("{name}.tmp"));

	fs::create_dir_all(folder)?;
	fs::write(&draft, content)?;
	fs::rename(draft, folder.join(format!("{name}.json")))
}

/// 設定ファイルにあるウィジェットの名前を、アプリの Info.plist から読む。
fn names(bundle: &NSBundle) -> Vec<String> {
	let value = bundle
		.objectForInfoDictionaryKey(&NSString::from_str(NAMES_KEY))
		.and_then(|value| value.downcast::<NSArray>().ok());

	value
		.iter()
		.flat_map(|list| list.iter())
		.filter_map(|name| name.downcast::<NSString>().ok())
		.map(|name| name.to_string())
		.collect()
}

/// アプリと拡張機能の両方から読めるフォルダーの起点を返す。
///
/// 実機向けの配布版は、CLI が Info.plist に書く App Group の共有フォルダーを使う。
/// シミュレーターでは、端末ごとの共有フォルダーを使う。
#[cfg(target_os = "ios")]
fn home() -> Option<PathBuf> {
	let group = NSBundle::mainBundle()
		.objectForInfoDictionaryKey(&NSString::from_str(GROUP_KEY))
		.and_then(|value| value.downcast::<NSString>().ok());

	match group {
		Some(group) => {
			let url = objc2_foundation::NSFileManager::defaultManager()
				.containerURLForSecurityApplicationGroupIdentifier(&group)?;

			Some(url.path()?.to_string().into())
		}
		None => std::env::var_os("SIMULATOR_SHARED_RESOURCES_DIRECTORY").map(PathBuf::from),
	}
}

/// アプリと拡張機能の両方から読めるフォルダーの起点を返す。拡張機能には、CLI が署名の設定で
/// このアプリのフォルダーだけの読み取りを許す。
#[cfg(not(target_os = "ios"))]
fn home() -> Option<PathBuf> {
	Some(objc2_foundation::NSHomeDirectory().to_string().into())
}

/// アプリに入っているライブラリから、描き直しを頼む関数を取り出す。
fn load(library: &Path) -> Option<Reload> {
	let path = CString::new(library.as_os_str().as_bytes()).ok()?;
	let symbol: &CStr = c"ruvo_widgets_reload";
	// SAFETY: 署名したアプリの中の、CLI が作ったライブラリだけを開く。文字列は NUL で終わる。
	let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };

	if handle.is_null() {
		return None;
	}

	// SAFETY: handle は開けたことを確かめたもので、閉じない。
	let function = unsafe { dlsym(handle, symbol.as_ptr()) };

	if function.is_null() {
		return None;
	}

	// SAFETY: swift/Reload.swift がこの名前で、同じ引数の C の関数を公開している。
	Some(unsafe { std::mem::transmute::<*mut c_void, Reload>(function) })
}
