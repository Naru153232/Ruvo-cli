//! デスクトップのバックグラウンド処理。TS の `ruvo/background-tasks` を Windows と Linux で動かす。
//!
//! 主な機能
//! - 種類ごとに一つの予約と、開始時刻、通信、電源の条件の確認
//! - 始まった処理の番号と、時間切れの管理
//!
//! iOS と違い、OS に予約する仕組みは使わない。アプリが起動している間に、ウィンドウの最小化や
//! ほかのアプリの後ろでも動く。予約はアプリの終了で消える。時刻を待つスレッドは最初に使うときに作る。

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ruvo_platform::{DeviceError, NativeCall, ServiceReply};
use serde_json::{Value, json};

use crate::native::{Outcome, deliver};

/// 機能の名前。
pub(crate) const MODULE: &str = "background";
/// 条件がそろわないときに、確かめ直すまでの時間。
const RETRY: Duration = Duration::from_secs(60);
/// 終わりを知らせない処理を打ち切るまでの時間。iOS の目安に合わせる。
const REFRESH_LIMIT: Duration = Duration::from_secs(30);
const PROCESSING_LIMIT: Duration = Duration::from_secs(10 * 60);
/// 一度に待つ最長の時間。時計を合わせ直したときや、スリープの後に確かめるため。
const LONGEST: Duration = Duration::from_secs(60);

/// 予約の条件を調べる、OS ごとの関数。予約のスレッドから呼ぶ。
#[derive(Clone, Copy)]
pub struct Conditions {
	/// ネットワークにつながっているか。
	pub online: fn() -> bool,
	/// 電源につながっているか。電池のない PC では true。
	pub on_power: fn() -> bool,
	/// 電池の残量 (0 から 1、電池がなければ None) と状態の名前。`ruvo/system` で使う。
	pub battery: fn() -> (Option<f64>, &'static str),
	/// 省電力の設定が有効か。
	pub low_power: fn() -> bool,
}

static CONDITIONS: OnceLock<Conditions> = OnceLock::new();
static SCHEDULER: OnceLock<Sender<(u64, NativeCall)>> = OnceLock::new();

/// 一つの種類の予約。
struct Job {
	/// TS に見せる、1970 年からのミリ秒。
	earliest: Option<f64>,
	/// 次に条件を確かめる時刻。同じ単位。
	next: f64,
	network: bool,
	power: bool,
}

/// 予約のスレッドが持つ状態。
#[derive(Default)]
struct Scheduler {
	jobs: BTreeMap<&'static str, Job>,
	running: BTreeMap<u64, Instant>,
	last: u64,
}

/// 条件の調べ方を決める。最初の予約より前に一度だけ呼ぶ。
pub(crate) fn set_conditions(conditions: Conditions) {
	crate::system::set_conditions(conditions);
	let _ = CONDITIONS.set(conditions);
}

/// 呼び出しを予約のスレッドに渡す。
pub(crate) fn start(token: u64, call: NativeCall) {
	let sender = SCHEDULER.get_or_init(|| {
		let (sender, receiver) = mpsc::channel();

		thread::spawn(move || Scheduler::default().run(&receiver));
		sender
	});

	if sender.send((token, call)).is_err() {
		deliver(Outcome::Reply(token, Err(DeviceError::Unavailable)));
	}
}

/// 今の時刻を、JS の Date と同じミリ秒で返す。
fn now() -> f64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0.0, |time| time.as_secs_f64() * 1000.0)
}

/// 続けて届く値として、画面のスレッドに渡す。
fn emit(name: &str, data: Value) {
	deliver(Outcome::Event {
		module: MODULE.to_owned(),
		name: name.to_owned(),
		data: data.to_string(),
	});
}

/// 種類の名前を確かめる。
fn kind(args: &Value) -> Result<&'static str, DeviceError> {
	match args["kind"].as_str() {
		Some("refresh") => Ok("refresh"),
		Some("processing") => Ok("processing"),
		_ => Err(DeviceError::Invalid),
	}
}

impl Scheduler {
	/// 呼び出しと、次の時刻のどちらか早いほうまで待つことを繰り返す。
	fn run(mut self, receiver: &Receiver<(u64, NativeCall)>) {
		loop {
			let received = match self.wait() {
				Some(time) => receiver.recv_timeout(time),
				None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
			};

			match received {
				Ok((token, call)) => {
					let result = self
						.call(&call)
						.map(|value| ServiceReply::Json(value.to_string()));

					deliver(Outcome::Reply(token, result));
				}
				Err(RecvTimeoutError::Timeout) => {}
				Err(RecvTimeoutError::Disconnected) => return,
			}

			self.expire();
			self.begin();
		}
	}

	/// 次に何かを確かめるまでの時間。予約も実行中の処理もなければ None。
	fn wait(&self) -> Option<Duration> {
		let now_ms = now();
		let current = Instant::now();
		let jobs = self
			.jobs
			.values()
			.map(|job| Duration::from_secs_f64((job.next - now_ms).clamp(0.0, 60_000.0) / 1000.0));
		let running = self
			.running
			.values()
			.map(|limit| limit.saturating_duration_since(current));

		jobs.chain(running).min().map(|time| time.min(LONGEST))
	}

	/// 手続きを一つ実行する。
	fn call(&mut self, call: &NativeCall) -> Result<Value, DeviceError> {
		let args: Value = serde_json::from_str(&call.args).map_err(|_| DeviceError::Invalid)?;

		match call.method.as_str() {
			"schedule" => {
				let kind = kind(&args)?;
				let earliest = args["earliest"].as_f64();

				self.jobs.insert(
					kind,
					Job {
						earliest,
						next: earliest.unwrap_or(0.0),
						network: args["network"] == true,
						power: args["power"] == true,
					},
				);
				Ok(Value::Null)
			}
			"cancel" => {
				self.jobs.remove(kind(&args)?);
				Ok(Value::Null)
			}
			"cancelAll" => {
				self.jobs.clear();
				Ok(Value::Null)
			}
			"pending" => Ok(self
				.jobs
				.iter()
				.map(|(kind, job)| json!({ "kind": kind, "earliest": job.earliest }))
				.collect()),
			"complete" => {
				let id = args["runId"].as_str().and_then(|id| id.parse().ok());

				Ok(json!(id.is_some_and(|id: u64| {
					self.running.remove(&id).is_some()
				})))
			}
			_ => Err(DeviceError::Unavailable),
		}
	}

	/// 終わりの知らせがない処理を打ち切る。
	fn expire(&mut self) {
		let current = Instant::now();

		self.running.retain(|id, limit| {
			if *limit > current {
				return true;
			}

			emit("expire", json!({ "runId": id.to_string() }));
			false
		});
	}

	/// 時刻の来た予約のうち、条件のそろったものを始める。
	fn begin(&mut self) {
		let time = now();
		let conditions = CONDITIONS.get();
		let mut started = Vec::new();

		self.jobs.retain(|kind, job| {
			if job.next > time {
				return true;
			}

			let ready = conditions.is_none_or(|conditions| {
				(!job.network || (conditions.online)()) && (!job.power || (conditions.on_power)())
			});

			if !ready {
				job.next = time + RETRY.as_secs_f64() * 1000.0;
				return true;
			}

			started.push(*kind);
			false
		});

		for kind in started {
			let limit = if kind == "refresh" {
				REFRESH_LIMIT
			} else {
				PROCESSING_LIMIT
			};

			self.last += 1;
			self.running.insert(self.last, Instant::now() + limit);
			emit(
				"run",
				json!({ "runId": self.last.to_string(), "kind": kind }),
			);
		}
	}
}
