//! OS への画像の展開依頼を数え、描画器への受け渡しまでを確かめる。

use std::cell::Cell;

use ruvo_platform::{AssetBytes, Size, Viewport};
use ruvo_protocol::{Asset, Module, Update};
use ruvo_render_cpu::CpuRenderer;

use super::*;

struct Decoder(Rc<Cell<usize>>);

impl Os for Decoder {
	/// Linux と Windows に共通する処理を調べる。
	fn name(&self) -> &'static str {
		"linux"
	}

	/// ファイルは使わない。
	fn data_directory(&self) -> Option<PathBuf> {
		None
	}

	/// クリップボードは使わない。
	fn read_clipboard(&mut self) -> Option<String> {
		None
	}

	/// ほかのアプリを開かない。
	fn open_url(&mut self, _: &str) -> Result<(), DeviceError> {
		Err(DeviceError::Unavailable)
	}

	/// クリップボードには書き込まない。
	fn write_clipboard(&mut self, _: &str) -> Result<(), DeviceError> {
		Err(DeviceError::Unavailable)
	}

	/// 縮小したロゴだけを展開できる。
	fn decode(&mut self, data: &[u8]) -> Option<Picture> {
		self.0.set(self.0.get() + 1);
		(data == b"logo").then(|| Picture {
			width: 512,
			height: 512,
			pixels: vec![255; 512 * 512 * 4],
			size: Size {
				width: 1024.0,
				height: 1024.0,
			},
		})
	}

	/// バックグラウンドの処理は始めない。
	#[cfg(feature = "native")]
	fn conditions(&self) -> crate::Conditions {
		crate::Conditions {
			online: || false,
			on_power: || true,
			battery: || (None, "unknown"),
			low_power: || false,
		}
	}
}

/// 通信した画像も同梱した画像も同じ展開待ちに入れる。
fn platform(decoded: Rc<Cell<usize>>, requests: Rc<RefCell<Requests>>) -> DesktopPlatform {
	let os = Box::new(Decoder(decoded));

	#[cfg(feature = "development")]
	return DesktopPlatform::new(os, requests, None);
	#[cfg(not(feature = "development"))]
	DesktopPlatform::new(os, requests, "test")
}

/// 100 行あっても画素の展開は一度だけで、配置用の大きさはすべての要素に返す。
#[test]
fn decodes_repeated_rows_once() {
	let decoded = Rc::new(Cell::new(0));
	let requests = Rc::<RefCell<Requests>>::default();
	let mut engine = crate::DesktopEngine::new(
		platform(decoded.clone(), requests.clone()),
		ruvo_js_quickjs::QuickJsEngine::new().unwrap(),
		ruvo_text_parley::ParleyText::new(),
		Viewport::new(20., 20., 1.),
	)
	.unwrap();
	let code = "const commands = [['create',1,'view']];
		for (let id = 2; id < 102; id++) {
			commands.push(['create',id,'image'],
				['prop',id,'src','ruvo-asset:src/logo.png'],['insert',1,id,null]);
		}
		commands.push(['root',1]);
		globalThis.__ruvo.commit(commands);";

	engine.apply_update(Update {
		rev: 1,
		entry: "src/App.tsx".into(),
		modules: vec![Module {
			id: "src/App.tsx".into(),
			code: code.into(),
			map: None,
		}],
		assets: vec![Asset {
			id: "src/logo.png".into(),
			data: b"logo".to_vec(),
		}],
		..Update::default()
	});
	let mut renderer = CpuRenderer::new();
	let results = requests.take().images.install(&mut renderer, String::new);

	assert_eq!(decoded.get(), 1);
	assert_eq!(results.len(), 100);
	for (_, result) in results {
		assert_eq!(
			result.unwrap(),
			Size {
				width: 1024.0,
				height: 1024.0
			}
		);
	}
}

/// 失敗は同じ回だけで共有し、次の回には再試行する。
#[test]
fn retries_failed_decodes_in_the_next_batch() {
	let decoded = Rc::new(Cell::new(0));
	let requests = Rc::<RefCell<Requests>>::default();
	let mut platform = platform(decoded.clone(), requests.clone());

	assert!(!platform.load_image_data(1, b"broken"));
	assert!(!platform.load_image_asset(2, &AssetBytes::from(b"broken".to_vec())));
	assert_eq!(decoded.get(), 1);
	assert!(requests.take().images.is_empty());
	assert!(!platform.load_image_data(3, b"broken"));
	assert_eq!(decoded.get(), 2);
}
