//! Windows と Linux の配布版にアプリのアイコンを入れる。

use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::icons::Image;

/// ウィンドウと一覧に使う大きさ。Linux のホストもこの大きさを前提に読む。
const SIDE: u32 = 256;

/// 実行ファイルのリソースにアイコンを書く。署名より前に呼ぶ。
#[cfg(windows)]
pub(super) fn windows(executable: &Path, icon: &Path) -> Result<()> {
	use std::ffi::c_void;
	use std::os::windows::ffi::OsStrExt;

	use anyhow::ensure;

	use crate::icons::WindowsIcon;

	const RT_ICON: usize = 3;
	const RT_GROUP_ICON: usize = 14;

	#[link(name = "kernel32")]
	unsafe extern "system" {
		fn BeginUpdateResourceW(file: *const u16, delete: i32) -> *mut c_void;
		fn UpdateResourceW(
			update: *mut c_void,
			kind: usize,
			name: usize,
			language: u16,
			data: *const u8,
			size: u32,
		) -> i32;
		fn EndUpdateResourceW(update: *mut c_void, discard: i32) -> i32;
	}

	let icon = WindowsIcon::new(&Image::read(icon)?)?;
	let file: Vec<u16> = executable.as_os_str().encode_wide().chain([0]).collect();
	// SAFETY: file は NUL で終わり、呼び出しの間生きている。
	let update = unsafe { BeginUpdateResourceW(file.as_ptr(), 0) };

	ensure!(!update.is_null(), "Cannot set the icon of the executable");
	let images = icon
		.images
		.iter()
		.enumerate()
		.map(|(index, data)| (RT_ICON, index + 1, data));
	// 表の番号 1 を、ホストがウィンドウのアイコンとして読む。
	let written = images
		.chain([(RT_GROUP_ICON, 1, &icon.group)])
		.all(|(kind, name, data)| {
			// SAFETY: update は有効で、data は呼び出しの間生きている。OS は中身を複写する。
			// 種類と番号は、整数をポインターに見せる MAKEINTRESOURCE の形で渡す。
			unsafe { UpdateResourceW(update, kind, name, 0, data.as_ptr(), data.len() as u32) != 0 }
		});
	// SAFETY: update は一度だけ閉じる。失敗していれば変更を捨てる。
	let saved = unsafe { EndUpdateResourceW(update, i32::from(!written)) != 0 };

	ensure!(written && saved, "Cannot set the icon of the executable");
	Ok(())
}

/// Windows の配布版は Windows でだけ作るので、ほかの OS では呼ばれない。
#[cfg(not(windows))]
pub(super) fn windows(_executable: &Path, icon: &Path) -> Result<()> {
	crate::icons::WindowsIcon::new(&Image::read(icon)?)?;
	Ok(())
}

/// アイコンの画像と、アプリの一覧に登録する `install.sh` を置く。
pub(super) fn linux(
	folder: &Path,
	resources: &Path,
	icon: &Path,
	name: &str,
	identifier: &str,
) -> Result<()> {
	let image = Image::read(icon)?.resized(SIDE);

	fs::write(folder.join("icon.png"), image.png()?)?;
	// ホストが画像の展開なしで読めるように、画素をそのまま置く。
	fs::write(resources.join("window-icon.rgba"), &image.pixels)?;
	let script = folder.join("install.sh");

	fs::write(&script, install_script(name, identifier))?;

	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;

		fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
	}

	Ok(())
}

/// 置いた場所を実行時に調べて、デスクトップの項目を書く。名前は引用した本文に置き、実行しない。
fn install_script(name: &str, identifier: &str) -> String {
	let name = name.replace('\\', "\\\\");

	format!(
		r#"#!/bin/sh
# このアプリを、今の利用者のアプリの一覧に登録する。フォルダーを移したら実行し直す。
set -eu
dir=$(cd "$(dirname "$0")" && pwd)
apps="${{XDG_DATA_HOME:-$HOME/.local/share}}/applications"
mkdir -p "$apps"
{{
	cat <<'END'
[Desktop Entry]
Type=Application
Name={name}
StartupWMClass={identifier}
END
	printf 'Exec="%s/Ruvo"\nIcon=%s/icon.png\n' "$dir" "$dir"
}} > "$apps/{identifier}.desktop"
"#
	)
}
