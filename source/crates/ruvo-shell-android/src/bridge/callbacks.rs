//! ホストから Java の画面や端末機能を呼び出す。

use super::{JavaServices, write_log};
use crate::picture::upright;
use crate::services::{Image, Services};
use jni::objects::{JByteArray, JIntArray, JString};
use jni::{JValue, jni_sig, jni_str};
#[cfg(feature = "haptics")]
use ruvo_platform::Impact;
use ruvo_platform::{
	DeviceError, DeviceSupport, LogLevel, ScreenOptions, ScreenOrientation, StatusBarContent,
};

/// 最初に展開するときの、長い辺の上限。カメラの写真をそのまま展開すると1枚で約48MBになり、
/// 数枚でアプリが終了させられる。大きく広げたときは、描画器が元のファイルから展開し直す。
const MAX_IMAGE_SIDE: u16 = 2048;

impl Services for JavaServices {
	/// logcat に出す。
	fn log(&self, level: LogLevel, message: &str) {
		write_log(level, message);
	}

	/// ホストを作るときだけ端末のヒープの目安を取得する。
	fn memory_class(&self) -> i32 {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("memoryClass"),
				jni_sig!(() -> jint),
				&[],
			)?
			.i()
		})
		.unwrap_or_default()
	}

	/// JS が止まったときだけ、APK から同じスクリプトを読む。
	fn application_script(&self) -> Option<Vec<u8>> {
		self.call(|env, callbacks| {
			let value = env.call_method(
				callbacks,
				jni_str!("applicationScript"),
				jni_sig!(() -> [jbyte]),
				&[],
			)?;
			let object = value.l()?;

			if object.is_null() {
				return Ok(None);
			}

			let script = env.cast_local::<JByteArray>(object)?;
			let bytes = env.convert_byte_array(&script)?;

			env.delete_local_ref(script);
			Ok(Some(bytes))
		})?
	}

	/// 起動時にアプリ専用ディレクトリを一度取得する。JS 側には共有しない。
	#[cfg(any(feature = "storage", feature = "files"))]
	fn storage_directory(&self) -> Option<std::path::PathBuf> {
		self.call(|env, callbacks| {
			let value = env.call_method(
				callbacks,
				jni_str!("storageDirectory"),
				jni_sig!(() -> java.lang.String),
				&[],
			)?;
			let object = value.l()?;

			if object.is_null() {
				return Ok(None);
			}

			let text = env.cast_local::<JString>(object)?;

			Ok(Some(std::path::PathBuf::from(text.try_to_string(env)?)))
		})?
	}

	/// クリップボードを読む。OS が利用者に読み取りを知らせることがある。
	fn read_clipboard(&self) -> Option<String> {
		self.call(|env, callbacks| {
			let value = env.call_method(
				callbacks,
				jni_str!("readClipboard"),
				jni_sig!(() -> java.lang.String),
				&[],
			)?;
			let object = value.l()?;

			if object.is_null() {
				return Ok(None);
			}

			let text = env.cast_local::<JString>(object)?;

			text.try_to_string(env).map(Some)
		})?
	}

	/// ホストの対応状況を一度の JNI 呼び出しで取得する。
	fn device_support(&self) -> DeviceSupport {
		let bits = self
			.call(|env, callbacks| {
				env.call_method(
					callbacks,
					jni_str!("deviceSupport"),
					jni_sig!(() -> jint),
					&[],
				)?
				.i()
			})
			.unwrap_or_default();

		DeviceSupport {
			clipboard_write: bits & 1 != 0,
			haptics: cfg!(feature = "haptics") && bits & 2 != 0,
		}
	}

	/// 番号の意味は HostCallbacks.java の setScreen と同じ。
	fn set_screen(&self, options: ScreenOptions) {
		let content = match options.status_bar_content {
			StatusBarContent::Auto => 0,
			StatusBarContent::Light => 1,
			StatusBarContent::Dark => 2,
		};
		let orientation = match options.orientation {
			ScreenOrientation::Auto => 0,
			ScreenOrientation::Portrait => 1,
			ScreenOrientation::Landscape => 2,
		};

		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("setScreen"),
				jni_sig!((jboolean, jint, jint, jboolean) -> void),
				&[
					JValue::Bool(options.status_bar_hidden),
					JValue::Int(content),
					JValue::Int(orientation),
					JValue::Bool(options.keep_awake),
				],
			)?
			.v()
		});
	}

	/// URL を開くアプリがなければ拒否とする。
	fn open_url(&self, url: &str) -> std::result::Result<(), DeviceError> {
		let accepted = self.call(|env, callbacks| {
			let url = env.new_string(url)?;

			env.call_method(
				callbacks,
				jni_str!("openUrl"),
				jni_sig!((java.lang.String) -> jboolean),
				&[JValue::Object(&url)],
			)?
			.z()
		});

		accepted
			.ok_or(DeviceError::Io)?
			.then_some(())
			.ok_or(DeviceError::Denied)
	}

	/// クリップボードに書く。Java が返す拒否と JNI の失敗を区別する。
	fn write_clipboard(&self, text: &str) -> std::result::Result<(), DeviceError> {
		let accepted = self.call(|env, callbacks| {
			let text = env.new_string(text)?;

			env.call_method(
				callbacks,
				jni_str!("writeClipboard"),
				jni_sig!((java.lang.String) -> jboolean),
				&[JValue::Object(&text)],
			)?
			.z()
		});

		accepted
			.ok_or(DeviceError::Io)?
			.then_some(())
			.ok_or(DeviceError::Denied)
	}

	/// 動作環境だけを調べる。位置の許可を要求しない。
	#[cfg(feature = "location")]
	fn supports_location(&self) -> bool {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("supportsLocation"),
				jni_sig!(() -> jboolean),
				&[],
			)?
			.z()
		})
		.unwrap_or(false)
	}

	/// Java が返す許可状態を検証する。
	#[cfg(feature = "location")]
	fn location_permission(
		&self,
	) -> std::result::Result<ruvo_platform::LocationPermission, DeviceError> {
		use ruvo_platform::LocationPermission::*;

		match self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("locationPermission"),
				jni_sig!(() -> jint),
				&[],
			)?
			.i()
		}) {
			Some(0) => Ok(Prompt),
			Some(1) => Ok(Granted),
			Some(2) => Ok(Denied),
			Some(3) => Ok(Unknown),
			Some(4) => Err(DeviceError::Unavailable),
			_ => Err(DeviceError::Io),
		}
	}

	/// 呼び出しから戻るまでは結果を返さず、ホスト番号で結果を対応付ける。
	#[cfg(feature = "location")]
	fn start_location(&self, token: u64) -> std::result::Result<(), DeviceError> {
		let accepted = self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("startLocation"),
				jni_sig!((jlong) -> jboolean),
				&[JValue::Long(token as i64)],
			)?
			.z()
		});

		accepted
			.ok_or(DeviceError::Io)?
			.then_some(())
			.ok_or(DeviceError::Busy)
	}

	/// まだ終わっていない同じ番号の処理だけを止める。
	#[cfg(feature = "location")]
	fn cancel_location(&self, token: u64) {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("cancelLocation"),
				jni_sig!((jlong) -> void),
				&[JValue::Long(token as i64)],
			)?
			.v()
		});
	}

	/// Java が返すビットを対応状況にする。
	#[cfg(feature = "services")]
	fn service_support(&self) -> ruvo_platform::ServiceSupport {
		super::service::support(self)
	}

	/// 依頼を Java の窓口に渡す。
	#[cfg(feature = "services")]
	fn start_service(
		&self,
		token: u64,
		request: ruvo_platform::ServiceRequest,
		scope: &str,
	) -> std::result::Result<(), DeviceError> {
		super::service::start(self, token, request, scope)
	}

	/// 依頼を取り消す。
	#[cfg(feature = "services")]
	fn cancel_service(&self, token: u64) {
		super::service::cancel(self, token);
	}

	/// 再生を含む構成かを Java に問い合わせる。
	#[cfg(feature = "media")]
	fn supports_media(&self) -> bool {
		super::media::available(self)
	}

	/// 準備を Java に頼む。
	#[cfg(feature = "media")]
	fn open_media(
		&self,
		id: u64,
		source: &ruvo_platform::MediaSource,
	) -> std::result::Result<(), DeviceError> {
		super::media::open(self, id, source)
	}

	/// 開いた再生に指示する。
	#[cfg(feature = "media")]
	fn control_media(&self, id: u64, command: ruvo_platform::MediaCommand) {
		super::media::control(self, id, command);
	}

	/// 動画の表示を置き換える。
	#[cfg(feature = "video")]
	fn set_overlays(&self, values: &[f64]) {
		super::media::set_overlays(self, values);
	}

	/// アプリの UI 部品を置き直す。
	#[cfg(feature = "native")]
	fn set_native_views(&self, json: &str) {
		self.call(|env, callbacks| {
			let text = env.new_string(json)?;

			env.call_method(
				callbacks,
				jni_str!("setNativeViews"),
				jni_sig!((java.lang.String) -> void),
				&[JValue::Object(&text)],
			)?
			.v()
		});
	}

	/// OS の部品の標準の大きさを読む。
	fn control_sizes(&self) -> Option<String> {
		self.call(|env, callbacks| {
			let value = env
				.call_method(
					callbacks,
					jni_str!("controlSizes"),
					jni_sig!(() -> java.lang.String),
					&[],
				)?
				.l()?;
			let text = env.cast_local::<JString>(value)?;

			text.try_to_string(env)
		})
	}

	/// OS の部品を置き直す。
	fn set_controls(&self, json: &str) {
		self.call(|env, callbacks| {
			let text = env.new_string(json)?;

			env.call_method(
				callbacks,
				jni_str!("setControls"),
				jni_sig!((java.lang.String) -> void),
				&[JValue::Object(&text)],
			)?
			.v()
		});
	}

	/// 警告かメニューを開く。
	fn open_dialog(&self, json: &str) {
		self.call(|env, callbacks| {
			let text = env.new_string(json)?;

			env.call_method(
				callbacks,
				jni_str!("openDialog"),
				jni_sig!((java.lang.String) -> void),
				&[JValue::Object(&text)],
			)?
			.v()
		});
	}

	/// 開いた警告かメニューを閉じる。
	fn close_dialog(&self, id: u32) {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("closeDialog"),
				jni_sig!((jlong) -> void),
				&[JValue::Long(i64::from(id))],
			)?
			.v()
		});
	}

	/// システムの撮影機能の有無を返す。
	#[cfg(feature = "camera")]
	fn supports_camera(&self) -> bool {
		super::camera::available(self)
	}

	/// UI スレッドでの撮影を予約する。
	#[cfg(feature = "camera")]
	fn start_capture(&self, token: u64) -> std::result::Result<(), DeviceError> {
		super::camera::start(self, token)
	}

	/// 予約または結果待ちを取り消す。
	#[cfg(feature = "camera")]
	fn cancel_capture(&self, token: u64) {
		super::camera::cancel(self, token);
	}

	/// 実行中のアプリで通知サービスが利用できるかを調べる。
	#[cfg(feature = "notifications")]
	fn supports_notifications(&self) -> bool {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("supportsNotifications"),
				jni_sig!(() -> jboolean),
				&[],
			)?
			.z()
		})
		.unwrap_or(false)
	}

	/// タイトルと本文は JNI のローカル参照で渡し、結果は別の UI イベントで受け取る。
	#[cfg(feature = "notifications")]
	fn start_notification(
		&self,
		request: ruvo_platform::NotificationRequest,
	) -> std::result::Result<(), DeviceError> {
		use ruvo_platform::NotificationAction::*;
		// 値のない項目は、空の文字列、-1 のバッジ、0 の日時で渡す。
		let empty = ("", "", "", "", -1, 0);
		let (action, (title, body, id, link, badge, at)) = match &request.action {
			Query => (0, empty),
			Request | RequestSound => (1, empty),
			ListScheduled => (7, empty),
			Unschedule(id) => (8, ("", "", id.as_str(), "", -1, 0)),
			Show { title, body } => (2, (title.as_str(), body.as_str(), "", "", -1, 0)),
			Post(notice) | Schedule(notice, _) => (
				match request.action {
					Schedule(_, false) => 9,
					Schedule(_, true) => 10,
					_ => 3,
				},
				(
					notice.title.as_str(),
					notice.body.as_str(),
					notice.id.as_deref().unwrap_or(""),
					notice.link.as_deref().unwrap_or(""),
					notice.badge.map_or(-1, |count| count as i32),
					notice.at.unwrap_or(0) as i64,
				),
			),
			Cancel(Some(id)) => (4, ("", "", id.as_str(), "", -1, 0)),
			Cancel(None) => (5, empty),
			Badge(count) => (6, ("", "", "", "", *count as i32, 0)),
		};
		let accepted = self.call(|env, callbacks| {
			let title = env.new_string(title)?;
			let body = env.new_string(body)?;
			let id = env.new_string(id)?;
			let link = env.new_string(link)?;

			env.call_method(
				callbacks,
				jni_str!("startNotification"),
				jni_sig!(
					(
						jlong,
						jint,
						java.lang.String,
						java.lang.String,
						java.lang.String,
						java.lang.String,
						jint,
						jlong
					) -> jboolean
				),
				&[
					JValue::Long(request.token as i64),
					JValue::Int(action),
					JValue::Object(&title),
					JValue::Object(&body),
					JValue::Object(&id),
					JValue::Object(&link),
					JValue::Int(badge),
					JValue::Long(at),
				],
			)?
			.z()
		});

		accepted
			.ok_or(DeviceError::Io)?
			.then_some(())
			.ok_or(DeviceError::Busy)
	}

	/// 遅れて届く OS の返事は、共通側も同じ番号で照合する。
	#[cfg(feature = "notifications")]
	fn cancel_notification(&self, token: u64) {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("cancelNotification"),
				jni_sig!((jlong) -> void),
				&[JValue::Long(token as i64)],
			)?
			.v()
		});
	}

	/// ウィジェットを置ける端末かを調べる。
	#[cfg(feature = "widgets")]
	fn supports_widgets(&self) -> bool {
		self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("supportsWidgets"),
				jni_sig!(() -> jboolean),
				&[],
			)?
			.z()
		})
		.unwrap_or(false)
	}

	/// Java が返す番号を、更新の結果に直す。
	#[cfg(feature = "widgets")]
	fn update_widget(&self, name: &str, content: &str) -> std::result::Result<(), DeviceError> {
		let code = self.call(|env, callbacks| {
			let name = env.new_string(name)?;
			let content = env.new_string(content)?;

			env.call_method(
				callbacks,
				jni_str!("updateWidget"),
				jni_sig!((java.lang.String, java.lang.String) -> jint),
				&[JValue::Object(&name), JValue::Object(&content)],
			)?
			.i()
		});

		match code {
			Some(0) => Ok(()),
			Some(1) => Err(DeviceError::Invalid),
			_ => Err(DeviceError::Io),
		}
	}

	/// OS の定数への変換をビューに任せる。
	#[cfg(feature = "haptics")]
	fn impact(&self, style: Impact) -> std::result::Result<(), DeviceError> {
		let number = match style {
			Impact::Light => 0,
			Impact::Medium => 1,
			Impact::Heavy => 2,
			Impact::Selection => 3,
			Impact::Success => 4,
			Impact::Warning => 5,
			Impact::Error => 6,
		};
		let accepted = self.call(|env, callbacks| {
			env.call_method(
				callbacks,
				jni_str!("impact"),
				jni_sig!((jint) -> jboolean),
				&[JValue::Int(number)],
			)?
			.z()
		});

		accepted
			.ok_or(DeviceError::Io)?
			.then_some(())
			.ok_or(DeviceError::Denied)
	}

	/// Android の機能で画像を読む。
	fn decode_image(&self, data: &[u8]) -> Option<Image> {
		self.decode_image_within(data, MAX_IMAGE_SIDE)
	}

	/// 長い辺の上限を Java に伝えて読む。
	fn decode_image_within(&self, data: &[u8], max: u16) -> Option<Image> {
		let (image, orientation) = self.call(|env, callbacks| {
			let data = env.byte_array_from_slice(data)?;
			let size = JIntArray::new(env, 5)?;
			let pixels = env.call_method(
				callbacks,
				jni_str!("decodeImage"),
				jni_sig!((data: [jbyte], size: [jint], max: jint) -> [jbyte]),
				&[
					JValue::Object(&data),
					JValue::Object(&size),
					JValue::Int(max.into()),
				],
			)?;
			let pixels = pixels.l()?;

			if pixels.is_null() {
				return Ok(None);
			}

			let pixels = env.cast_local::<JByteArray>(pixels)?;
			let bytes = env.convert_byte_array(&pixels)?;

			// 大きな写真では、向きを直す間に同じ画素を何枚も持たないよう、ここで手放す。
			env.delete_local_ref(pixels);

			let mut values = [0; 5];

			size.get_region(env, 0, &mut values)?;
			let [width, height, orientation, natural_width, natural_height] = values;
			let sides = u16::try_from(width).ok().zip(u16::try_from(height).ok());

			Ok(sides.map(|(width, height)| {
				let image = Image {
					width,
					height,
					pixels: bytes,
					// 縮める前の大きさを書かない実装では、展開した大きさを使う。
					natural: ruvo_platform::Size {
						width: natural_width.max(width.into()) as f32,
						height: natural_height.max(height.into()) as f32,
					},
				};

				(image, orientation)
			}))
		})??;

		Some(upright(image, orientation))
	}
}
