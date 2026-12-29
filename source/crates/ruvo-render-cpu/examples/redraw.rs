//! サンプルアプリを操作したときの、1フレームの描画時間とメモリを測る。
//!
//! 使い方: `cargo run --release --locked -p ruvo-render-cpu --example redraw`
//! `RUVO_PARTIAL_REDRAW=1` を付けると、変わった部分だけを描き直す。
//! JS、レイアウト、OSへの転送は含まない。

#[path = "../tests/support/app.rs"]
mod app;

use std::path::Path;
use std::time::Instant;

use app::{App, EXAMPLES};
use ruvo_platform::{Scene, Viewport};
use ruvo_render_cpu::CpuRenderer;

/// 測定する画面。docs/benchmarks.md のmacOSの測定と同じ、800x600の2倍。
const VIEWPORT: (f32, f32, f32) = (800.0, 600.0, 2.0);

/// 小さい順に並べ、割合の位置にある値を返す。
fn percentile(samples: &mut [f64], percent: usize) -> f64 {
	samples.sort_by(f64::total_cmp);
	samples[(samples.len() * percent).div_ceil(100).max(1) - 1]
}

/// 今の常駐メモリと最大の常駐メモリをMiBで返す。Linux以外では測らない。
fn memory() -> Option<(f64, f64)> {
	let status = std::fs::read_to_string("/proc/self/status").ok()?;
	let read = |name: &str| {
		let line = status.lines().find(|line| line.starts_with(name))?;
		let kib: f64 = line.split_whitespace().nth(1)?.parse().ok()?;

		Some(kib / 1024.0)
	};

	Some((read("VmRSS:")?, read("VmHWM:")?))
}

/// 1つのアプリを操作し、頼まれたフレームの描画時間を表にする。
fn measure(name: &str, mut app: App) {
	let mut renderer = CpuRenderer::new();

	renderer.set_partial(std::env::var_os("RUVO_PARTIAL_REDRAW").is_some());

	let mut samples = Vec::new();

	app.exercise(|scene: &Scene| {
		let start = Instant::now();

		std::hint::black_box(renderer.draw(scene).pixels);
		samples.push(start.elapsed().as_secs_f64() * 1000.0);
	});

	let first = samples.remove(0);
	let (median, p95) = (percentile(&mut samples, 50), percentile(&mut samples, 95));
	let count = samples.len();

	println!("| {name} | {count} | {first:.2} | {median:.2} | {p95:.2} |");
}

/// すべてのアプリを順に測る。
fn main() {
	let (width, height, scale) = VIEWPORT;
	let viewport = || Viewport::new(width, height, scale);

	println!("| アプリ | フレーム | 最初 ms | 中央値 ms | p95 ms |");
	println!("|---|---:|---:|---:|---:|");

	for name in EXAMPLES {
		measure(name, App::example(name, viewport()));
	}

	let feed = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/feed");

	measure("長い一覧", App::load(&feed, viewport()));

	if let Some((now, peak)) = memory() {
		println!("\n常駐メモリ {now:.1} MiB、最大 {peak:.1} MiB");
	}
}
