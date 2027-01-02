//! 配布用の署名の指定を、環境変数と設定から集めて確かめる。
//!
//! iOS と Android は `--release` で、macOS と Windows は指定があるときに `ruvo build` で署名する。
//!
//! 合言葉は環境変数の名前だけを持ち回り、値は読み取らず、引数にも出力にも出さない。

use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::cache::Optimization;
use crate::config::Config;
use crate::platform::{Development, Platform};
use crate::store::{self, apple::Account};

const STORE_PASSWORD: &str = "RUVO_ANDROID_KEYSTORE_PASSWORD";
const KEY_PASSWORD: &str = "RUVO_ANDROID_KEY_PASSWORD";

/// ストア向けのビルドの指定。
#[derive(Debug, Clone)]
pub enum Release {
	Android(AndroidRelease),
	Ios(IosRelease),
}

/// AAB の署名に使うもの。
#[derive(Debug, Clone)]
pub struct AndroidRelease {
	pub keystore: PathBuf,
	pub alias: String,
	/// 合言葉を持つ環境変数の名前。
	pub store_password_env: &'static str,
	pub key_password_env: &'static str,
	/// bundletool の jar。なければ `bundletool` コマンドを使う。
	pub bundletool: Option<PathBuf>,
	/// 環境変数の代わりに子プロセスへ渡す、覚えていた合言葉。
	pub password: Option<String>,
	/// 送るときのサービスアカウントの JSON。
	pub play: Option<PathBuf>,
}

/// IPA の署名に使うもの。
#[derive(Debug, Clone)]
pub struct IosRelease {
	pub signing: IosKeys,
	pub build_number: u32,
	/// App Store Connect に送るときのアカウント。
	pub submit: Option<Account>,
}

/// IPA の署名の方法。
#[derive(Debug, Clone)]
pub enum IosKeys {
	/// 指定した証明書とプロファイルで署名する。
	Manual {
		identity: String,
		profile: PathBuf,
		/// 拡張機能を持つアプリだけが必要とする。
		widget_profile: Option<PathBuf>,
	},
	/// Xcode の自動署名。証明書とプロファイルは Xcode が作る。
	Automatic(Account),
	/// つないだ実機に直接入れる開発用の署名。IPA ではなく `.app` を作る。
	Development(Development),
}

/// ビルドの呼び出しで選ぶもの。
#[derive(Debug, Clone, Copy)]
pub struct ReleaseOptions {
	pub submit: bool,
	/// 足りない値を端末で尋ねてよい。
	pub interactive: bool,
}

/// macOS と Windows の署名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopSigning {
	Macos(String),
	Windows(String),
}

impl DesktopSigning {
	/// 指定がなければ何もしない。形の誤りは、ビルドの前に知らせる。
	pub fn resolve(platform: Platform, config: &Config) -> Result<Option<Self>> {
		Ok(match platform {
			Platform::Macos => {
				value("RUVO_MACOS_IDENTITY", &config.signing.macos.identity).map(Self::Macos)
			}
			Platform::Windows => value(
				"RUVO_WINDOWS_THUMBPRINT",
				&config.signing.windows.thumbprint,
			)
			.map(|text| {
				// 証明書の画面からコピーすると、空白が入る。
				let thumbprint: String = text.split_whitespace().collect();

				ensure!(
					thumbprint.len() == 40 && thumbprint.bytes().all(|c| c.is_ascii_hexdigit()),
					"signing.windows.thumbprint must be the 40 hex digits of the certificate thumbprint"
				);
				Ok(Self::Windows(thumbprint))
			})
			.transpose()?,
			_ => None,
		})
	}
}

/// 環境変数を優先し、なければ設定の値を使う。空の値は指定がないとみなす。
fn value(variable: &str, configured: &Option<String>) -> Option<String> {
	env::var(variable)
		.ok()
		.or_else(|| configured.clone())
		.filter(|text| !text.is_empty())
}

/// 必要な指定を取り出す。
fn required(variable: &str, key: &str, configured: &Option<String>) -> Result<String> {
	value(variable, configured).with_context(|| {
		format!(
			"Signing is not configured. Set the environment variable {variable} or {key} in ruvo.config.ts"
		)
	})
}

/// 相対パスはプロジェクトから数える。ファイルの中身は読まない。
pub fn file(root: &Path, path: &str) -> Result<PathBuf> {
	let path = root.join(path);

	ensure!(path.is_file(), "{} does not exist", path.display());
	path.canonicalize()
		.with_context(|| format!("Cannot open {}", path.display()))
}

impl Release {
	/// `--install` で iOS の実機に入れるときの指定。
	pub fn install_ios(
		root: &Path,
		config: &Config,
		device: &str,
		interactive: bool,
	) -> Result<Self> {
		ensure!(
			config
				.app_id
				.as_ref()
				.is_some_and(|id| !id.eq_ignore_ascii_case("dev.ruvo.app.local")),
			"--install requires an appId specific to the app"
		);

		Ok(Self::Ios(IosRelease {
			signing: IosKeys::Development(Development {
				account: store::apple::development_account(root, config, interactive)?,
				device: device.to_owned(),
			}),
			build_number: config.build_number.unwrap_or(1),
			submit: None,
		}))
	}

	/// 時間のかかる処理の前に、足りない指定をまとめて知らせる。
	pub fn resolve(
		root: &Path,
		platform: Platform,
		config: &Config,
		options: ReleaseOptions,
	) -> Result<Self> {
		ensure!(
			config
				.app_id
				.as_ref()
				.is_some_and(|id| !id.eq_ignore_ascii_case("dev.ruvo.app.local")),
			"--release requires an appId specific to the app"
		);
		ensure!(
			!matches!(config.build.optimize, Optimization::Debug),
			"--release does not allow optimize debug"
		);
		let build_number = config.build_number.unwrap_or(1);

		let app = config.app_id.as_deref().unwrap_or_default();

		match platform {
			Platform::Android => {
				let signing = &config.signing.android;
				let keystore = value("RUVO_ANDROID_KEYSTORE", &signing.keystore);
				let own = keystore.is_some();
				let (keystore, alias, password) = match keystore {
					Some(keystore) => {
						let alias = required(
							"RUVO_ANDROID_KEY_ALIAS",
							"signing.android.keyAlias",
							&signing.key_alias,
						)?;
						let keystore = file(root, &keystore)?;
						let password = match env::var_os(STORE_PASSWORD) {
							Some(_) => None,
							None => Some(store::android::password(
								app,
								&keystore,
								&alias,
								options.interactive,
							)?),
						};

						(keystore, alias, password)
					}
					// 指定がなければ、アプリごとの鍵を一度だけ作る。
					None => {
						let (keystore, alias, password) = store::android::generated(app)?;

						(keystore, alias, Some(password))
					}
				};
				// 鍵の合言葉を分けていなければ、キーストアと同じものを使う。
				let key_password_env = if own && env::var_os(KEY_PASSWORD).is_some() {
					KEY_PASSWORD
				} else {
					STORE_PASSWORD
				};
				let play = options
					.submit
					.then(|| store::android::service_account(root, config, options.interactive))
					.transpose()?;

				Ok(Self::Android(AndroidRelease {
					keystore,
					alias,
					store_password_env: STORE_PASSWORD,
					key_password_env,
					bundletool: env::var_os("RUVO_BUNDLETOOL").map(PathBuf::from),
					password,
					play,
				}))
			}
			Platform::Ios => {
				let signing = &config.signing.ios;
				let identity = value("RUVO_IOS_IDENTITY", &signing.identity);
				let profile = value(
					"RUVO_IOS_PROVISIONING_PROFILE",
					&signing.provisioning_profile,
				);

				// App Store は、アイコンのないアプリを受け付けない。
				ensure!(
					config.icon.is_some(),
					"iOS --release requires icon (1024 pixel PNG without transparency)"
				);
				let keys = match (identity, profile) {
					// どちらの指定もなければ、Xcode の自動署名にする。
					(None, None) => IosKeys::Automatic(store::apple::account(
						root,
						config,
						options.interactive,
					)?),
					(Some(identity), Some(profile)) => {
						let widget_profile = value(
							"RUVO_IOS_WIDGET_PROVISIONING_PROFILE",
							&signing.widget_provisioning_profile,
						)
						.map(|path| file(root, &path))
						.transpose()?;

						IosKeys::Manual {
							identity,
							profile: file(root, &profile)?,
							widget_profile,
						}
					}
					_ => bail!(
						"Set both signing.ios.identity and signing.ios.provisioningProfile, or neither for automatic signing"
					),
				};
				let submit = match (&keys, options.submit) {
					(_, false) => None,
					(IosKeys::Automatic(account), true) => Some(account.clone()),
					(IosKeys::Development(_), true) => None,
					(IosKeys::Manual { .. }, true) => {
						Some(store::apple::account(root, config, options.interactive)?)
					}
				};

				Ok(Self::Ios(IosRelease {
					signing: keys,
					build_number,
					submit,
				}))
			}
			_ => bail!("--release supports only ios and android"),
		}
	}

	/// ビルドで作った配布物をストアに送る。
	pub fn submit(&self, output: &Path, identifier: &str, track: &str) -> Result<()> {
		match self {
			Self::Android(AndroidRelease {
				play: Some(account),
				..
			}) => store::android::upload(account, identifier, &output.join("Ruvo.aab"), track),
			Self::Ios(IosRelease {
				submit: Some(account),
				..
			}) => store::apple::upload(account, output),
			_ => Ok(()),
		}
	}
}
