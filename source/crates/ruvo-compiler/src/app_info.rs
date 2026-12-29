//! `ruvo/app-info` を、プロジェクトの設定にある名前、アイコン、起動画面の色で作る。
//!
//! 起動画面の既定の表示 (`<SplashView />`) が使う。設定の誤りは CLI が知らせるので、
//! 読めない項目は SDK の既定値と同じ扱いにする。

use ruvo_protocol::{ASSET_PREFIX, Module};

use crate::{CONFIG_FILE, Compiler, Walk, assets, module, parse_config, resolve};

/// SDK の中で、このモジュールを指す id。
pub(crate) const ID: &str = "ruvo/app-info";

impl Compiler {
	/// 設定を読み、アイコンがあれば asset として加えてから、モジュールを作る。
	pub(crate) fn app_info(&mut self, walk: &mut Walk) {
		let config = crate::read(&self.root, CONFIG_FILE)
			.ok()
			.and_then(|source| parse_config(&source).ok())
			.unwrap_or_default();
		let name = config["name"].as_str().unwrap_or("Ruvo");
		let icon = config["icon"]
			.as_str()
			.map(|file| file.trim_start_matches("./"))
			.filter(|file| assets::is_asset(file) && resolve::local_file(&self.root, file).is_ok());

		if let Some(icon) = icon {
			self.visit(icon, walk);
		}

		let icon = icon.map(|file| format!("{ASSET_PREFIX}{file}"));
		let color = config["splash"]["backgroundColor"].as_str();
		let literal = |value: Option<&str>| value.map_or("undefined".to_owned(), module::quote);
		let code = format!(
			"export const appName = {};\nexport const appIcon = {};\nexport const splashColor = {};\n",
			module::quote(name),
			literal(icon.as_deref()),
			literal(color),
		);

		walk.state.modules.push(Module {
			id: ID.to_owned(),
			code: module::to_function_body(&code),
			map: None,
		});
	}
}
