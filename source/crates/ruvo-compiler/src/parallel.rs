//! 全変換のとき、互いに独立なスクリプトの読み込みと変換を複数のスレッドで先に済ませる。
//!
//! 評価順と診断の順は、この後の逐次の探索が今までどおり決める。ここでは結果を
//! 用意するだけで、失敗したファイルは逐次の探索がもう一度変換して診断を出す。

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::script::Script;
use crate::{Compiler, assets, cache, resolve, sdk};

/// 同時に動かすスレッドの上限。構文木を同時に持つ数を抑える。
const MAX_THREADS: usize = 8;

/// 追加するスレッドのスタックの大きさ。既定の 2 MiB では、入れ子の深いファイルの
/// 構文解析が逐次のときより先に溢れるため、主スレッドと同じ程度にする。
const STACK_SIZE: usize = 8 * 1024 * 1024;

/// 1 スレッドに割り当てる最小のファイル数。少なければスレッドを増やさない。
const FILES_PER_THREAD: usize = 4;

/// 使うスレッドの数。CPU の数（指定があればその数）、上限、仕事の量の最小にする。
fn threads(jobs: usize, limit: Option<usize>) -> usize {
	let cores = thread::available_parallelism().map_or(1, usize::from);
	let allowed = limit.unwrap_or(cores).min(MAX_THREADS);

	allowed.min(jobs / FILES_PER_THREAD).max(1)
}

/// `jobs` の各要素に `work` を適用し、同じ順に結果を返す。
pub(crate) fn map<T: Sync, R: Send>(
	jobs: &[T],
	limit: Option<usize>,
	work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
	let count = threads(jobs.len(), limit);

	if count == 1 {
		return jobs.iter().map(work).collect();
	}

	// 番号を 1 つずつ取り合うので、重いファイルが片方のスレッドに偏らない。
	let next = AtomicUsize::new(0);
	let run = || {
		let mut done = Vec::new();

		loop {
			let index = next.fetch_add(1, Ordering::Relaxed);

			let Some(job) = jobs.get(index) else {
				break;
			};

			done.push((index, work(job)));
		}

		done
	};
	let mut results: Vec<(usize, R)> = thread::scope(|scope| {
		// スレッドを作れなかった分は、残りのスレッドと呼び出し元が引き受ける。
		let workers: Vec<_> = (1..count)
			.filter_map(|_| {
				let builder = thread::Builder::new().stack_size(STACK_SIZE);

				builder.spawn_scoped(scope, run).ok()
			})
			.collect();
		let mut all = run();

		for worker in workers {
			// 変換中の panic は、逐次で実行した場合と同じく呼び出し元に伝える。
			match worker.join() {
				Ok(done) => all.extend(done),
				Err(panic) => std::panic::resume_unwind(panic),
			}
		}

		all
	});

	results.sort_by_key(|(index, _)| *index);
	results.into_iter().map(|(_, result)| result).collect()
}

/// 先に用意した 1 ファイル分の結果。
enum Loaded {
	Script(Script),
	Sheet(crate::Sheet),
}

impl Compiler {
	/// 全変換で使うスレッドの上限を指定する。1 なら並列にしない。
	/// 指定しなければ CPU の数に合わせ、多くても 8 にする。
	pub fn with_max_threads(mut self, threads: usize) -> Self {
		self.threads = Some(threads.max(1));
		self
	}

	/// 逐次の探索と同じ条件で、ここで読んでよいスクリプトか CSS かを調べる。
	fn is_plain_file(&self, id: &str) -> bool {
		sdk::lookup(id).is_none()
			&& !assets::is_asset(id)
			&& resolve::local_file(&self.root, id).is_ok()
	}

	/// エントリから import をたどり、同じ深さのスクリプトと CSS をまとめて用意する。
	/// CSS の `@import` の先は、順序を決める逐次の探索に任せる。
	pub(crate) fn prefetch(&mut self, sources: &crate::barrel::Sources) {
		let mut seen = HashSet::new();
		let mut level = vec![self.entry.clone()];

		if !resolve::is_script(&self.entry) {
			return;
		}

		while !level.is_empty() {
			level.retain(|id| seen.insert(id.clone()) && self.is_plain_file(id));

			let (root, entry, store) = (&self.root, &self.entry, self.cache.as_ref());
			let env = &self.public_env;
			let loaded: Vec<Option<Loaded>> = map(&level, self.threads, |id| {
				if resolve::is_css(id) {
					return crate::load_sheet(root, id).ok().map(Loaded::Sheet);
				}

				let script = cache::load_script(sources, entry, store, env, id).ok()?;

				Some(Loaded::Script(script))
			});
			let mut next = Vec::new();

			for (id, loaded) in level.into_iter().zip(loaded) {
				match loaded {
					Some(Loaded::Script(script)) => {
						next.extend(script.imports.iter().map(|import| import.id.clone()));
						self.scripts.insert(id, script);
					}
					Some(Loaded::Sheet(sheet)) => {
						self.styles.insert(id, sheet);
					}
					None => {}
				}
			}

			level = next;
		}
	}
}

#[cfg(test)]
mod tests {
	use super::map;

	/// 仕事の数がスレッドの数より多くても少なくても、結果は入力と同じ順に並ぶ。
	#[test]
	fn results_keep_the_input_order() {
		assert_eq!(super::threads(7, Some(4)), 1);
		assert_eq!(super::threads(8, Some(4)), 2);
		assert_eq!(super::threads(1000, Some(4)), 4);
		assert_eq!(super::threads(1000, Some(64)), super::MAX_THREADS);
		assert_eq!(super::threads(1000, Some(1)), 1);

		for count in [0, 1, 3, 4, 64, 1000] {
			let jobs: Vec<usize> = (0..count).collect();
			let doubled = map(&jobs, Some(4), |job| job * 2);

			assert_eq!(doubled, jobs.iter().map(|job| job * 2).collect::<Vec<_>>());
		}
	}

	/// 別のスレッドで起きた panic も、呼び出し元に同じ内容で届く。
	#[test]
	fn worker_panics_reach_the_caller() {
		let jobs: Vec<usize> = (0..256).collect();
		let result = std::panic::catch_unwind(|| {
			map(&jobs, Some(4), |job| {
				assert!(*job != 200, "200 番で失敗");
				*job
			})
		});
		let panic = result.unwrap_err();
		let message = panic.downcast_ref::<&str>().copied();

		assert_eq!(message, Some("200 番で失敗"));
	}
}
