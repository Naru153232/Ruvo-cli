//! 起動先や作る対象の指定がないときに、ターミナルの一覧から選んでもらう。

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;

use crate::config::Config;
use crate::platform::Platform;

/// この PC で作れて、設定の `platforms` と `filter` に合う対象を一覧から選ぶ。
///
/// 呼ぶ側は、質問に答えられる端末かを先に確かめる。画面なしの確認用は一覧に出さない。
pub fn platform(config: &Config, filter: impl Fn(Platform) -> bool) -> Result<Platform> {
	let platforms: Vec<Platform> = Platform::value_variants()
		.iter()
		.copied()
		.filter(|&platform| platform != Platform::Headless)
		.filter(|&platform| platform.check_host().is_ok())
		.filter(|&platform| config.check_platform(platform).is_ok())
		.filter(|&platform| filter(platform))
		.collect();

	ensure!(
		!platforms.is_empty(),
		"No target can be built with these options on this computer"
	);
	let labels: Vec<String> = platforms
		.iter()
		.map(|platform| platform.name().to_string())
		.collect();
	let index = crate::language::select(&crate::i18n::tr("Choose a target"), &labels, 0)?
		.context("No target was chosen")?;

	Ok(platforms[index])
}
