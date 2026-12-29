//! ネイティブホストが共有する設定とテキストファイル。最初の操作まで作業スレッドを持たない。
//! 完了の通知は Engine のタイマーで受け取り、OS のオブジェクトを別スレッドに渡さない。

#[cfg(feature = "settings")]
mod file;
#[cfg(feature = "files")]
mod files;
mod private;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::thread;

use ruvo_platform::{STORAGE_IN_FLIGHT, StorageBackend, StorageError, StorageOp, StorageResult};

struct Job {
	id: u64,
	op: StorageOp,
	cancelled: Arc<AtomicBool>,
}

struct Worker {
	send: SyncSender<Job>,
	done: Receiver<(u64, StorageResult)>,
}

/// 同一の Engine から受け付けた順に処理する。保存先はホストが指定する。
pub struct FileStorage {
	base: PathBuf,
	scope: String,
	worker: Option<Worker>,
	pending: BTreeMap<u64, Arc<AtomicBool>>,
}

impl FileStorage {
	/// CLI が用意したプロジェクトの識別値だけを開発用の領域に割り当てる。
	pub fn for_project(base: PathBuf, scope: &str) -> Option<Self> {
		if scope.len() != 64 || !scope.bytes().all(|b| b.is_ascii_hexdigit()) {
			return None;
		}

		Self::new(base, &format!("dev-{scope}"))
	}

	/// OS が与えた基準ディレクトリと、ホストが選んだ単一の領域名だけを使用する。
	pub fn new(base: PathBuf, scope: &str) -> Option<Self> {
		if !base.is_absolute()
			|| scope.len() > 240
			|| !scope.starts_with(|c: char| c.is_ascii_alphanumeric())
			|| !scope
				.bytes()
				.all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
		{
			return None;
		}

		Some(Self {
			base,
			scope: scope.to_owned(),
			worker: None,
			pending: BTreeMap::new(),
		})
	}

	/// 仕事がなければ受信待ちで休止する。送り手を破棄するとスレッドも終了する。
	fn start(&self) -> Result<Worker, StorageError> {
		let (send, inbox) = mpsc::sync_channel::<Job>(STORAGE_IN_FLIGHT);
		let (replies, done) = mpsc::channel();
		let base = self.base.clone();
		let scope = self.scope.clone();

		thread::Builder::new()
			.name("ruvo-storage".to_owned())
			.spawn(move || {
				for job in inbox {
					let result = private::execute(&base, &scope, job.op, &job.cancelled);

					if replies.send((job.id, result)).is_err() {
						break;
					}
				}
			})
			.map_err(|_| StorageError::Unavailable)?;
		Ok(Worker { send, done })
	}
}

impl StorageBackend for FileStorage {
	/// 設定を同梱した配布物かどうかを返す。
	fn supports_settings(&self) -> bool {
		cfg!(feature = "settings")
	}

	/// ファイルの実装が存在する場合だけ SDK に公開する。
	fn supports_files(&self) -> bool {
		cfg!(feature = "files")
	}

	/// 作業が詰まっても画面を止めず、受け付けられなかった依頼を返す。
	fn submit(&mut self, id: u64, op: StorageOp) -> Result<(), StorageError> {
		match &op {
			StorageOp::File(_) if !self.supports_files() => return Err(StorageError::Unavailable),
			StorageOp::File(_) => {}
			_ if !self.supports_settings() => return Err(StorageError::Unavailable),
			_ => {}
		}

		op.validate()?;

		if self.pending.contains_key(&id) {
			return Err(StorageError::Invalid);
		}

		if self.pending.len() >= STORAGE_IN_FLIGHT {
			return Err(StorageError::Busy);
		}

		if self.worker.is_none() {
			self.worker = Some(self.start()?);
		}

		let cancelled = Arc::new(AtomicBool::new(false));
		let job = Job {
			id,
			op,
			cancelled: cancelled.clone(),
		};
		let worker = self.worker.as_ref().ok_or(StorageError::Unavailable)?;

		worker.send.try_send(job).map_err(|error| match error {
			TrySendError::Full(_) => StorageError::Busy,
			TrySendError::Disconnected(_) => StorageError::Unavailable,
		})?;
		self.pending.insert(id, cancelled);
		Ok(())
	}

	/// 実行前および書き換え確定前に確認する印を付ける。
	fn cancel(&mut self, id: u64) {
		if let Some(job) = self.pending.get(&id) {
			job.store(true, Ordering::Release);
		}
	}

	/// 先に終わった要求から一度だけ返す。異常終了時も相手を待たせ続けない。
	fn poll(&mut self) -> Option<(u64, StorageResult)> {
		let worker = self.worker.as_ref()?;

		match worker.done.try_recv() {
			Ok((id, result)) => {
				self.pending.remove(&id);
				Some((id, result))
			}
			Err(TryRecvError::Empty) => None,
			Err(TryRecvError::Disconnected) => {
				let (id, _) = self.pending.pop_first()?;

				if self.pending.is_empty() {
					self.worker = None;
				}

				Some((id, Err(StorageError::Unavailable)))
			}
		}
	}

	/// 受理済みの要求がすべて終われば Engine は起床の予約を止める。
	fn pending(&self) -> bool {
		!self.pending.is_empty()
	}
}
