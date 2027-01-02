//! 音声と動画の再生の指示を検査し、ホストの通知を SDK に渡す。
//!
//! 一回で終わる端末操作と違い、一つの再生から何度も通知が届く。SDK が付けた番号をそのまま使い、
//! 番号は同じ JS の中で再利用されないので、閉じた後に届いた通知を見分けられる。

use std::collections::{BTreeMap, HashMap};

use ruvo_platform::{
	AssetBytes, DeviceError, HTTP_URL_BYTES, HttpRequest, JsEngine, MEDIA_LIMIT, MediaCommand,
	MediaEvent, MediaKind, MediaSource, Platform, ScriptError, Time,
};
use ruvo_protocol::ASSET_PREFIX;
use serde_json::{Value, json};

use crate::script;

/// 開いている再生。
#[derive(Default)]
struct Item {
	kind: Option<MediaKind>,
	/// アプリが再生を望んでいるか。
	playing: bool,
	/// 背面にいる間だけ、Engine が止めているか。
	suspended: bool,
}

/// 開いている再生のまとまり。
#[derive(Default)]
pub(super) struct Media {
	items: BTreeMap<u64, Item>,
	background: bool,
	/// 設定の `allowHttp`。
	pub(super) allow_http: bool,
	/// 設定がなくて `http://` を断ったか。Engine が読み取って理由を記録する。
	pub(super) refused_http: bool,
}

/// 再生する場所を確かめる。https か http の URL か、アプリに含まれるファイルだけを認める。
fn source(assets: &HashMap<String, AssetBytes>, name: &str) -> Result<MediaSource, DeviceError> {
	let Some(id) = name.strip_prefix(ASSET_PREFIX) else {
		if name.len() > HTTP_URL_BYTES {
			return Err(DeviceError::TooLarge);
		}

		return HttpRequest::valid_address(name)
			.then(|| MediaSource::Url(name.to_owned()))
			.ok_or(DeviceError::Invalid);
	};
	let bytes = assets.get(id).ok_or(DeviceError::Io)?;
	let extension = id.rsplit_once('.').map_or("", |(_, extension)| extension);

	Ok(MediaSource::File {
		extension: extension.to_ascii_lowercase(),
		bytes: bytes.to_vec(),
	})
}

/// 開いた後の指示を読む。値の範囲が正しくなければ `None`。
fn command(args: &[Value]) -> Option<MediaCommand> {
	let name = args.first()?.as_str()?;
	let value = args.get(1);
	let number = value.and_then(Value::as_f64).filter(|n| n.is_finite());
	let flag = value.and_then(Value::as_bool);

	Some(match name {
		"play" => MediaCommand::Play,
		"pause" => MediaCommand::Pause,
		"seek" => MediaCommand::Seek(number?.max(0.0)),
		"volume" => MediaCommand::Volume(number?.clamp(0.0, 1.0)),
		"loop" => MediaCommand::Loop(flag?),
		"muted" => MediaCommand::Muted(flag?),
		"rate" => MediaCommand::Rate(number?.clamp(0.5, 2.0)),
		"close" => MediaCommand::Close,
		_ => return None,
	})
}

/// SDK の再生に通知を一件渡す。
fn notify(
	js: &mut impl JsEngine,
	now: Time,
	id: u64,
	event: MediaEvent,
) -> Result<(), ScriptError> {
	let payload = match event {
		MediaEvent::Ready {
			duration,
			width,
			height,
		} => json!({
			"id": id, "type": "ready", "duration": duration, "width": width, "height": height,
		}),
		MediaEvent::Playing => json!({ "id": id, "type": "playing" }),
		MediaEvent::Paused => json!({ "id": id, "type": "paused" }),
		MediaEvent::Time(time) => json!({ "id": id, "type": "time", "time": time }),
		MediaEvent::Ended => json!({ "id": id, "type": "ended" }),
		MediaEvent::Blocked => json!({ "id": id, "type": "blocked" }),
		MediaEvent::Failed(error) => {
			json!({ "id": id, "type": "failed", "error": error.code() })
		}
	};

	script::dispatch(js, now, 0, "mediaEvent", &payload).map(drop)
}

impl Media {
	/// JS が止まると誰も操作できないので、開いている再生をすべて閉じる。
	pub(super) fn stop(&mut self, platform: &mut impl Platform) {
		for id in std::mem::take(&mut self.items).into_keys() {
			platform.control_media(id, MediaCommand::Close);
		}
	}

	/// SDK の指示を一件処理する。開けなければ、その理由をすぐに知らせる。
	pub(super) fn request(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
		assets: &HashMap<String, AssetBytes>,
		id: u64,
		args: &[Value],
	) -> Result<(), ScriptError> {
		if id == 0 || id > (1 << 53) - 1 {
			return Ok(());
		}

		if args.first().and_then(Value::as_str) == Some("open") {
			if let Err(error) = self.open(platform, assets, id, &args[1..]) {
				return notify(js, platform.now(), id, MediaEvent::Failed(error));
			}

			return Ok(());
		}

		if let Some(command) = command(args) {
			self.control(platform, id, command);
		}

		Ok(())
	}

	/// 種類と場所を確かめて、ホストに開かせる。
	fn open(
		&mut self,
		platform: &mut impl Platform,
		assets: &HashMap<String, AssetBytes>,
		id: u64,
		args: &[Value],
	) -> Result<(), DeviceError> {
		let support = platform.media_support();
		let [Value::String(kind), Value::String(name)] = args else {
			return Err(DeviceError::Invalid);
		};
		let (kind, supported) = match kind.as_str() {
			"audio" => (MediaKind::Audio, support.audio),
			"video" => (MediaKind::Video, support.video),
			_ => return Err(DeviceError::Invalid),
		};

		if !supported {
			return Err(DeviceError::Unavailable);
		}

		if self.items.contains_key(&id) || self.items.len() >= MEDIA_LIMIT {
			return Err(DeviceError::Busy);
		}

		if name.starts_with("http://") && !self.allow_http {
			self.refused_http = true;
			return Err(DeviceError::Invalid);
		}

		platform.open_media(id, kind, source(assets, name)?)?;
		self.items.insert(
			id,
			Item {
				kind: Some(kind),
				..Item::default()
			},
		);
		Ok(())
	}

	/// 開いている再生に指示を渡す。背面で続けられないホストでは、再生を戻るまで待たせる。
	fn control(&mut self, platform: &mut impl Platform, id: u64, command: MediaCommand) {
		let waits = self.background && !platform.media_support().background;
		let Some(item) = self.items.get_mut(&id) else {
			return;
		};

		match command {
			MediaCommand::Play => {
				item.playing = true;
				item.suspended = waits;

				if waits {
					return;
				}
			}
			MediaCommand::Pause => {
				item.playing = false;
				item.suspended = false;
			}
			MediaCommand::Close => {
				self.items.remove(&id);
			}
			_ => {}
		}

		platform.control_media(id, command);
	}

	/// 開いている動画の番号か。
	pub(super) fn is_video(&self, id: u64) -> bool {
		self.items
			.get(&id)
			.is_some_and(|item| item.kind == Some(MediaKind::Video))
	}

	/// 前面と背面の切り替えに合わせて、再生中のものを止めるか、止めていたものを再開する。
	pub(super) fn set_background(&mut self, platform: &mut impl Platform, background: bool) {
		self.background = background;

		if platform.media_support().background {
			return;
		}

		for (id, item) in &mut self.items {
			if background && item.playing {
				item.suspended = true;
				platform.control_media(*id, MediaCommand::Pause);
			} else if !background && std::mem::take(&mut item.suspended) {
				platform.control_media(*id, MediaCommand::Play);
			}
		}
	}

	/// ホストの通知を SDK に渡す。閉じた再生のものなら `false` を返し、JS を起こさない。
	pub(super) fn event(
		&mut self,
		platform: &mut impl Platform,
		js: &mut impl JsEngine,
		id: u64,
		event: MediaEvent,
	) -> Result<bool, ScriptError> {
		let Some(item) = self.items.get_mut(&id) else {
			return Ok(false);
		};

		match event {
			MediaEvent::Playing => item.playing = true,
			// 背面にいる間だけ止めたものは、戻ったときに再開する。
			MediaEvent::Paused if item.suspended => {}
			MediaEvent::Paused | MediaEvent::Ended | MediaEvent::Blocked => item.playing = false,
			MediaEvent::Failed(_) => {
				self.items.remove(&id);
				platform.control_media(id, MediaCommand::Close);
			}
			MediaEvent::Ready { .. } | MediaEvent::Time(_) => {}
		}

		notify(js, platform.now(), id, event)?;
		Ok(true)
	}
}
