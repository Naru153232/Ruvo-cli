//! Web。wasm と静的ファイルを配信し、ブラウザを開く。
//!
//! 接続先とトークンは配信中だけ保持し、URL や標準エラーには出さない。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use anyhow::{Context, Result};

use super::{App, Driver, LaunchOptions, http};
use crate::cache::{Build, Toolchain};
use crate::icons::Image;

const PACKAGE: &str = "ruvo-shell-web";
const TARGET: &str = "wasm32-unknown-unknown";
const WASM: &str = "ruvo-shell-web.wasm";

/// ブラウザで動かす。
pub struct Web;

impl Driver for Web {
	/// ホストの rustc で wasm 向けに作る。
	fn build(&self, _toolchain: &Toolchain) -> Result<Build> {
		Ok(Build {
			optimize: None,
			features: Default::default(),
			platform: "web",
			package: PACKAGE,
			target: TARGET.to_string(),
			env: Vec::new(),
		})
	}

	/// `crates/ruvo-shell-web/web/` と wasm を1つのディレクトリにする。
	fn collect(&self, source: &Path, release_dir: &Path) -> Result<PathBuf> {
		let out = release_dir.join("ruvo-web");
		let _ = fs::remove_dir_all(&out);

		copy_dir(&source.join("crates").join(PACKAGE).join("web"), &out)?;
		// bin と cdylib では出力名が違う。
		let wasm = [WASM, "ruvo_shell_web.wasm"]
			.into_iter()
			.map(|name| release_dir.join(name))
			.find(|path| path.is_file())
			.context("There is no built wasm")?;

		fs::copy(wasm, out.join(WASM))?;
		Ok(out)
	}

	/// 配布用に明示したファイルだけを集め、接続設定や開発用の JS 評価処理を除く。
	fn collect_packaged(
		&self,
		source: &Path,
		release_dir: &Path,
		features: ruvo_compiler::NativeFeatures,
	) -> Result<PathBuf> {
		let out = release_dir.join("ruvo-web");

		if out.try_exists()? {
			fs::remove_dir_all(&out)?;
		}

		fs::create_dir(&out)?;
		let shell = source.join("crates").join(PACKAGE);

		for name in [
			"accessibility.js",
			"canvas-filters.js",
			"canvas-renderer.js",
			"device.js",
			"diagnostics.js",
			"elements.js",
			"engine.js",
			"entry-path.js",
			"fonts.js",
			"host.css",
			"images.js",
			"index.html",
			"keyboard-input.js",
			"lifecycle.js",
			"native-scroll.js",
			"pointer-input.js",
			"projector.js",
			"script-host.js",
			"selection-handles.js",
			"surface.js",
			"text-input.js",
			"viewport.js",
			"wasm-host.js",
			"wasm-memory.js",
		] {
			fs::copy(shell.join("web").join(name), out.join(name))
				.with_context(|| format!("The web host file {name} is missing"))?;
		}

		if features.audio || features.video {
			fs::copy(shell.join("web/media.js"), out.join("media.js"))
				.context("The web host media.js is missing")?;
			fs::write(
				out.join("features.js"),
				"export { createMediaImports as imports } from \"./media.js\";\n",
			)?;
		} else {
			fs::copy(shell.join("packaged/features.js"), out.join("features.js"))?;
		}

		fs::copy(shell.join("packaged/main.js"), out.join("main.js"))?;
		fs::copy(release_dir.join("ruvo_shell_web.wasm"), out.join(WASM))?;
		Ok(out)
	}

	/// 開発接続のないホストと、型検査済みのアプリをまとめる。
	fn package(
		&self,
		_source: &Path,
		artifact: &Path,
		staging: &Path,
		app: &crate::package::CompiledApp,
	) -> Result<()> {
		crate::cache::copy_artifact(artifact, staging)?;

		if app.minify {
			compact(staging)?;
		}

		let index = staging.join("index.html");
		let html = fs::read_to_string(&index)?;
		let name = app.escaped_name();
		let html = html
			.replace("<title>Ruvo</title>", &format!("<title>{name}</title>"))
			.replace("aria-label=\"Ruvo\"", &format!("aria-label=\"{name}\""));

		let mut html = page_settings(html, app.web);

		if let Some(icon) = &app.branding.icon {
			html = add_icons(
				&html,
				staging,
				icon,
				app.name,
				app.web.theme_color.as_deref(),
			)?;
		}

		fs::write(index, html)?;
		app.write(staging)
	}

	/// 配信を始めて、ブラウザを開く。
	fn launch(
		&self,
		artifact: &Path,
		url: &str,
		token: &str,
		options: &LaunchOptions,
	) -> Result<Box<dyn App>> {
		let address = http::serve(
			artifact.to_path_buf(),
			options.port,
			url,
			token,
			&options.storage_scope,
		)?;
		let page = format!("http://{address}/");

		if options.no_open || options.skip_browser {
			eprintln!("Open in your browser: {page}");
		} else if let Err(error) = open(&page, options.browser.as_deref()) {
			eprintln!("Cannot open the browser ({error:#}). Open it manually: {page}");
		} else {
			eprintln!("Opened the browser: http://{address}/");
		}

		Ok(Box::new(Browser))
	}
}

/// 配布用に選んだホストだけを圧縮し、描画の入口にまとめた部品を取り除く。
fn compact(folder: &Path) -> Result<()> {
	let mut scripts = BTreeMap::new();

	for entry in fs::read_dir(folder)? {
		let entry = entry?;
		let path = entry.path();

		match path.extension().and_then(|name| name.to_str()) {
			Some("js") => {
				let name = entry
					.file_name()
					.into_string()
					.map_err(|_| anyhow::anyhow!("Invalid Web host file name"))?;

				scripts.insert(name, fs::read_to_string(&path)?);
			}
			Some("css") => {
				let source = fs::read_to_string(&path)?;

				fs::write(&path, crate::optimize::css(&source))?;
			}
			_ => {}
		}
	}

	let names: Vec<_> = scripts.keys().cloned().collect();

	ruvo_compiler::compact_web_host(&mut scripts)?;

	for name in names {
		let path = folder.join(&name);

		if let Some(source) = scripts.get(&name) {
			fs::write(path, source)?;
		} else {
			fs::remove_file(path)?;
		}
	}

	Ok(())
}

/// タブ、ホーム画面、インストールで使うアイコンと、その一覧を置く。
fn add_icons(
	html: &str,
	folder: &Path,
	icon: &Path,
	name: &str,
	theme: Option<&str>,
) -> Result<String> {
	let source = Image::read(icon)?;

	for (file, side) in [
		("favicon.png", 48),
		("apple-touch-icon.png", 180),
		("icon-192.png", 192),
		("icon-512.png", 512),
	] {
		fs::write(folder.join(file), source.resized(side).png()?)?;
	}

	let icons: Vec<_> = [192, 512]
		.map(|side| {
			serde_json::json!({
				"src": format!("icon-{side}.png"),
				"sizes": format!("{side}x{side}"),
				"type": "image/png",
			})
		})
		.into();
	let mut manifest = serde_json::json!({
		"name": name,
		"start_url": ".",
		"display": "standalone",
		"icons": icons,
	});

	if let Some(theme) = theme {
		manifest["theme_color"] = theme.into();
	}

	fs::write(folder.join("manifest.webmanifest"), manifest.to_string())?;
	Ok(html.replace(
		"<link rel=\"icon\" href=\"data:,\" />",
		"<link rel=\"icon\" href=\"favicon.png\" />\n\t\t\
		 <link rel=\"apple-touch-icon\" href=\"apple-touch-icon.png\" />\n\t\t\
		 <link rel=\"manifest\" href=\"manifest.webmanifest\" />",
	))
}

/// `web` の欄の指定を index.html に書く。
fn page_settings(mut html: String, page: &crate::config::WebPage) -> String {
	if let Some(base) = &page.base {
		let base = crate::package::escape(base);

		html = html.replace("<base href=\"/\" />", &format!("<base href=\"{base}\" />"));
	}

	if let Some(lang) = &page.lang {
		let lang = crate::package::escape(lang);

		html = html.replace("<html lang=\"ja\">", &format!("<html lang=\"{lang}\">"));
	}

	for (name, value) in [
		("description", &page.description),
		("theme-color", &page.theme_color),
	] {
		if let Some(value) = value {
			let value = crate::package::escape(value);
			let tag = format!("<meta name=\"{name}\" content=\"{value}\" />\n\t</head>");

			html = html.replacen("</head>", &tag, 1);
		}
	}

	html
}

/// ブラウザは終了を検知できない。閉じても開き直せば全件が届く。
struct Browser;

impl App for Browser {
	/// 常に動いているとみなす。
	fn exited(&mut self) -> Result<Option<ExitStatus>> {
		Ok(None)
	}
}

/// ディレクトリの中身をコピーする。
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
	fs::create_dir_all(to)?;

	for entry in fs::read_dir(from).with_context(|| format!("{} does not exist", from.display()))? {
		let entry = entry?;
		let kind = entry.file_type()?;

		if !kind.is_dir() && !kind.is_file() {
			anyhow::bail!("Put only regular files and directories in the web root");
		}

		if kind.is_dir() {
			copy_dir(&entry.path(), &to.join(entry.file_name()))?;
		} else {
			fs::copy(entry.path(), to.join(entry.file_name()))?;
		}
	}

	Ok(())
}

/// OS の方法でブラウザを開く。
fn open(url: &str, browser: Option<&str>) -> Result<()> {
	let mut command;

	if cfg!(target_os = "macos") {
		command = Command::new("open");

		if let Some(name) = browser {
			command.args(["-a", app_name(name)]);
		}

		command.arg(url);
	} else if cfg!(windows) {
		if let Some(name) = browser {
			command = Command::new(if name == "edge" { "msedge" } else { name });
			command.arg(url);
		} else {
			command = Command::new("rundll32");
			command.args(["url.dll,FileProtocolHandler", url]);
		}
	} else {
		command = Command::new(match browser {
			Some("chrome") => "google-chrome",
			Some("edge") => "microsoft-edge",
			Some(name) => name,
			None => "xdg-open",
		});
		command.arg(url);
	}

	let mut child = command
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.spawn()?;

	// 終了を回収するだけ。ブラウザ本体が起動し続けても dev は止めない。
	std::thread::spawn(move || child.wait());
	Ok(())
}

/// macOS のアプリ名。
fn app_name(browser: &str) -> &str {
	match browser {
		"chrome" => "Google Chrome",
		"safari" => "Safari",
		"firefox" => "Firefox",
		"edge" => "Microsoft Edge",
		other => other,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Wasm のビルドを省く通常のテストでも、実際の JS が配布一覧だけでまとまることを確かめる。
	#[test]
	fn packaged_surface_keeps_shared_and_optional_modules() {
		let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
		let release = tempfile::tempdir().unwrap();

		fs::write(release.path().join("ruvo_shell_web.wasm"), []).unwrap();

		for audio in [false, true] {
			let features = ruvo_compiler::NativeFeatures {
				audio,
				..Default::default()
			};
			let out = Web
				.collect_packaged(&source, release.path(), features)
				.unwrap();

			compact(&out).unwrap();
			let surface = fs::read_to_string(out.join("surface.js")).unwrap();

			assert!(surface.contains("export async function mount("));
			assert!(surface.contains("./engine.js") && surface.contains("./diagnostics.js"));
			assert!(!out.join("wasm-host.js").exists());
			assert!(!out.join("connection.js").exists());
			assert_eq!(out.join("media.js").exists(), audio);
			let imports = fs::read_to_string(out.join("features.js")).unwrap();

			assert_eq!(imports.contains("./media.js"), audio);
		}
	}
}
