//! SDK を compiler に埋め込み、アプリが `node_modules` なしで動くようにする。

use std::path::Path;
use std::sync::OnceLock;

use crate::{Diagnostics, Module, script};

mod imports;

pub(crate) use imports::{missing_export, split_imports};

/// 型検査で使うファイル名と、埋め込むファイル名を一度だけ指定する。
macro_rules! source {
	($id:literal, $dir:literal, $file:literal) => {
		(
			$id,
			$file,
			include_str!(concat!("../../../packages/ruvo/src/", $dir, $file)),
		)
	};
}

/// モジュール ID、型検査用のファイル名、埋め込んだ TS ソース。雛形と変換で共有する。
pub const SDK_SOURCES: &[(&str, &str, &str)] = &[
	source!("ruvo", "", "index.ts"),
	source!("ruvo/core", "core/", "core.ts"),
	source!("ruvo/animation", "components/", "animation.ts"),
	source!("ruvo/app", "core/", "app.ts"),
	source!("ruvo/native-event", "core/", "native-event.ts"),
	source!("ruvo/responder", "core/", "responder.ts"),
	source!("ruvo/history", "navigation/", "history.ts"),
	source!("ruvo/navigation", "navigation/", "navigation.ts"),
	source!("ruvo/router", "navigation/", "router.ts"),
	source!("ruvo/restore", "navigation/", "restore.ts"),
	source!("ruvo/routes", "navigation/", "routes.ts"),
	source!("ruvo/native-stack", "navigation/", "native-stack.ts"),
	source!("ruvo/operation", "core/", "operation.ts"),
	source!("ruvo/storage-data", "data/", "storage-data.ts"),
	source!("ruvo/deadline", "core/", "deadline.ts"),
	source!("ruvo/network", "data/", "network.ts"),
	source!("ruvo/network-data", "data/", "network-data.ts"),
	source!("ruvo/network-mock", "data/", "network-mock.ts"),
	source!("ruvo/network-web", "data/", "network-web.ts"),
	source!("ruvo/websocket", "data/", "websocket.ts"),
	source!("ruvo/prompt", "components/", "prompt.ts"),
	source!("ruvo/secrets", "data/", "secrets.ts"),
	source!("ruvo/secret-data", "data/", "secret-data.ts"),
	source!("ruvo/secret-mock", "data/", "secret-mock.ts"),
	source!("ruvo/biometrics", "device/", "biometrics.ts"),
	source!("ruvo/biometric-data", "device/", "biometric-data.ts"),
	source!("ruvo/biometric-mock", "device/", "biometric-mock.ts"),
	source!("ruvo/file-picker", "data/", "file-picker.ts"),
	source!("ruvo/file-picker-data", "data/", "file-picker-data.ts"),
	source!("ruvo/file-picker-mock", "data/", "file-picker-mock.ts"),
	source!("ruvo/share", "data/", "share.ts"),
	source!("ruvo/share-data", "data/", "share-data.ts"),
	source!("ruvo/share-mock", "data/", "share-mock.ts"),
	source!("ruvo/device", "device/", "device.ts"),
	source!("ruvo/storage", "data/", "storage.ts"),
	source!("ruvo/media", "components/", "media.ts"),
	source!("ruvo/audio", "components/", "audio.ts"),
	source!("ruvo/video", "components/", "video.ts"),
	source!("ruvo/location", "device/", "location.ts"),
	source!("ruvo/location-data", "device/", "location-data.ts"),
	source!("ruvo/location-web", "device/", "location-web.ts"),
	source!("ruvo/location-mock", "device/", "location-mock.ts"),
	source!("ruvo/camera", "device/", "camera.ts"),
	source!("ruvo/camera-mock", "device/", "camera-mock.ts"),
	source!("ruvo/camera-size", "device/", "camera-size.ts"),
	source!("ruvo/camera-web", "device/", "camera-web.ts"),
	source!("ruvo/clipboard-mock", "data/", "clipboard-mock.ts"),
	source!("ruvo/clipboard", "data/", "clipboard.ts"),
	source!("ruvo/environment", "core/", "environment.ts"),
	source!("ruvo/haptics", "device/", "haptics.ts"),
	source!("ruvo/menu", "components/", "menu.ts"),
	source!("ruvo/window", "device/", "window.ts"),
	source!("ruvo/settings", "device/", "settings.ts"),
	source!("ruvo/screen", "device/", "screen.ts"),
	source!("ruvo/notification-data", "device/", "notification-data.ts"),
	source!("ruvo/notifications", "device/", "notifications.ts"),
	source!("ruvo/notification-mock", "device/", "notification-mock.ts"),
	source!("ruvo/widgets", "device/", "widgets.ts"),
	source!("ruvo/widget-actions", "device/", "widget-actions.ts"),
	source!("ruvo/native", "device/", "native.ts"),
	source!("ruvo/contacts", "device/", "contacts.ts"),
	source!("ruvo/calendar", "device/", "calendar.ts"),
	source!("ruvo/photos", "device/", "photos.ts"),
	source!("ruvo/photos-web", "device/", "photos-web.ts"),
	source!("ruvo/motion", "device/", "motion.ts"),
	source!("ruvo/live-activities", "device/", "live-activities.ts"),
	source!("ruvo/purchases", "device/", "purchases.ts"),
	source!("ruvo/app-review", "device/", "app-review.ts"),
	source!("ruvo/system", "device/", "system.ts"),
	source!("ruvo/system-web", "device/", "system-web.ts"),
	source!("ruvo/events", "device/", "events.ts"),
	source!("ruvo/events-web", "device/", "events-web.ts"),
	source!("ruvo/bottom-tabs", "components/", "bottom-tabs.ts"),
	source!("ruvo/bottom-tab", "components/", "bottom-tab.ts"),
	source!("ruvo/tab", "components/", "tab.ts"),
	source!("ruvo/tab-items", "components/", "tab-items.ts"),
	source!("ruvo/symbol-view", "components/", "symbol-view.ts"),
	source!("ruvo/web-view", "components/", "web-view.ts"),
	source!("ruvo/web-view-web", "components/", "web-view-web.ts"),
	source!("ruvo/map", "components/", "map.ts"),
	source!("ruvo/map-tiles", "components/", "map-tiles.ts"),
	source!("ruvo/pdf-view", "components/", "pdf-view.ts"),
	source!("ruvo/pdf-view-web", "components/", "pdf-view-web.ts"),
	source!("ruvo/document-data", "data/", "document-data.ts"),
	source!("ruvo/preview", "device/", "preview.ts"),
	source!("ruvo/apple-sign-in", "device/", "apple-sign-in.ts"),
	source!("ruvo/glass-panel", "components/", "glass-panel.ts"),
	source!("ruvo/native-tabs", "components/", "native-tabs.ts"),
	source!("ruvo/windows", "device/", "windows.ts"),
	source!("ruvo/windows-os", "device/", "windows-os.ts"),
	source!("ruvo/mac-os", "device/", "mac-os.ts"),
	source!("ruvo/testing", "", "testing.ts"),
	source!("ruvo/background-tasks", "device/", "background-tasks.ts"),
	source!("ruvo/push", "device/", "push.ts"),
	source!("ruvo/file-data", "data/", "file-data.ts"),
	source!("ruvo/file-web", "data/", "file-web.ts"),
	source!("ruvo/files", "data/", "files.ts"),
	source!("ruvo/react", "", "react.ts"),
	source!("ruvo/solid", "", "solid.ts"),
	source!("ruvo/solid-store", "", "solid-store.ts"),
	source!("ruvo/react-native", "compat/", "react-native.ts"),
	source!("ruvo/rn-style", "compat/", "rn-style.ts"),
	source!("ruvo/rn-api", "compat/", "rn-api.ts"),
	source!("ruvo/rn-components", "compat/", "rn-components.ts"),
	source!("ruvo/rn-controls", "compat/", "rn-controls.ts"),
	source!("ruvo/rn-scroll", "compat/", "rn-scroll.ts"),
	source!("ruvo/rn-lists", "compat/", "rn-lists.ts"),
	source!("ruvo/rn-dialogs", "compat/", "rn-dialogs.ts"),
	source!("ruvo/rn-device", "compat/", "rn-device.ts"),
	source!("ruvo/rn-animated", "compat/", "rn-animated.ts"),
	source!("ruvo/compat-safe-area", "compat/", "compat-safe-area.ts"),
	source!("ruvo/compat-svg", "compat/", "compat-svg.ts"),
	source!(
		"ruvo/compat-async-storage",
		"compat/",
		"compat-async-storage.ts"
	),
	source!(
		"ruvo/compat-linear-gradient",
		"compat/",
		"compat-linear-gradient.ts"
	),
	source!("ruvo/jsx-runtime", "", "jsx-runtime.ts"),
	source!("ruvo/markdown", "markdown/", "markdown.ts"),
	source!("ruvo/markdown-parser", "markdown/", "markdown-parser.ts"),
	source!("ruvo/markdown-syntax", "markdown/", "markdown-syntax.ts"),
	source!(
		"ruvo/markdown-block-state",
		"markdown/",
		"markdown-block-state.ts"
	),
	source!(
		"ruvo/markdown-block-start",
		"markdown/",
		"markdown-block-start.ts"
	),
	source!("ruvo/markdown-blocks", "markdown/", "markdown-blocks.ts"),
	source!(
		"ruvo/markdown-inline-state",
		"markdown/",
		"markdown-inline-state.ts"
	),
	source!(
		"ruvo/markdown-brackets",
		"markdown/",
		"markdown-brackets.ts"
	),
	source!("ruvo/markdown-inlines", "markdown/", "markdown-inlines.ts"),
	source!("ruvo/markdown-text", "markdown/", "markdown-text.ts"),
	source!(
		"ruvo/markdown-entities",
		"markdown/",
		"markdown-entities.ts"
	),
	source!("ruvo/markdown-html", "markdown/", "markdown-html.ts"),
	source!(
		"ruvo/markdown-highlight",
		"markdown/",
		"markdown-highlight.ts"
	),
	source!("ruvo/section-list", "components/", "section-list.ts"),
	source!("ruvo/pressable", "components/", "pressable.ts"),
	source!("ruvo/touchable", "components/", "touchable.ts"),
	source!("ruvo/pan-responder", "core/", "pan-responder.ts"),
	source!("ruvo/image", "components/", "image.ts"),
	source!("ruvo/canvas", "components/", "canvas.ts"),
	source!("ruvo/controls", "components/", "controls.ts"),
	source!("ruvo/form", "components/", "form.ts"),
	source!("ruvo/locale", "i18n/", "locale.ts"),
	source!("ruvo/messages", "i18n/", "messages.ts"),
	source!("ruvo/format", "i18n/", "format.ts"),
	source!("ruvo/i18n", "i18n/", "i18n.ts"),
	source!("ruvo/theme", "components/", "theme.ts"),
	source!("ruvo/resource", "core/", "resource.ts"),
	source!("ruvo/suspense", "core/", "suspense.ts"),
	source!("ruvo/persisted", "core/", "persisted.ts"),
	source!("ruvo/native-control", "components/", "native-control.ts"),
	source!("ruvo/choice-controls", "components/", "choice-controls.ts"),
	source!("ruvo/timer", "components/", "timer.ts"),
	source!("ruvo/bottom-sheet", "components/", "bottom-sheet.ts"),
	source!("ruvo/swipe-actions", "components/", "swipe-actions.ts"),
	source!("ruvo/popover", "components/", "popover.ts"),
	source!("ruvo/label", "components/", "label.ts"),
	source!("ruvo/share-link", "components/", "share-link.ts"),
	source!("ruvo/form-section", "components/", "form-section.ts"),
	source!("ruvo/toolbar", "components/", "toolbar.ts"),
	source!("ruvo/tree-view", "components/", "tree-view.ts"),
	source!("ruvo/data-table", "components/", "data-table.ts"),
	source!("ruvo/split-view", "components/", "split-view.ts"),
	source!("ruvo/view-that-fits", "components/", "view-that-fits.ts"),
	source!("ruvo/timeline-view", "components/", "timeline-view.ts"),
	source!(
		"ruvo/reorderable-list",
		"components/",
		"reorderable-list.ts"
	),
	source!("ruvo/chart", "components/", "chart.ts"),
	source!("ruvo/chart-shapes", "components/", "chart-shapes.ts"),
	source!("ruvo/pager", "components/", "pager.ts"),
	source!("ruvo/display", "components/", "display.ts"),
	source!("ruvo/native-dialog", "components/", "native-dialog.ts"),
	source!("ruvo/feedback", "components/", "feedback.ts"),
	source!("ruvo/linking", "navigation/", "linking.ts"),
	source!("ruvo/database", "data/", "database.ts"),
	source!("ruvo/refresh", "components/", "refresh.ts"),
	source!("ruvo/animated", "components/", "animated.ts"),
	source!("ruvo/modal-events", "components/", "modal-events.ts"),
	source!("ruvo/overlay", "components/", "overlay.ts"),
	source!("ruvo/context-menu", "components/", "context-menu.ts"),
	source!("ruvo/menu-layout", "components/", "menu-layout.ts"),
	source!("ruvo/menu-trigger", "components/", "menu-trigger.ts"),
	source!("ruvo/month-grid", "components/", "month-grid.ts"),
	source!("ruvo/wheel-picker", "components/", "wheel-picker.ts"),
	source!("ruvo/date-display", "components/", "date-display.ts"),
	source!(
		"ruvo/date-time-picker",
		"components/",
		"date-time-picker.ts"
	),
	source!("ruvo/color-value", "components/", "color-value.ts"),
	source!("ruvo/color-picker", "components/", "color-picker.ts"),
	source!("ruvo/gauge", "components/", "gauge.ts"),
	source!("ruvo/rating", "components/", "rating.ts"),
	source!("ruvo/combo-box", "components/", "combo-box.ts"),
	source!("ruvo/system-button", "components/", "system-button.ts"),
	source!("ruvo/paste-button", "components/", "paste-button.ts"),
	source!("ruvo/picker", "components/", "picker.ts"),
	source!("ruvo/list", "components/", "list.ts"),
	source!("ruvo/app-info", "device/", "app-info.ts"),
	source!("ruvo/splash", "components/", "splash.ts"),
	source!("ruvo/layout", "components/", "layout.ts"),
	source!("ruvo/props", "core/", "props.ts"),
	source!("ruvo/reactive", "core/", "reactive.ts"),
	source!("ruvo/references", "core/", "references.ts"),
	source!("ruvo/render", "core/", "render.ts"),
	source!("ruvo/render-pass", "core/", "render-pass.ts"),
	source!("ruvo/runtime", "core/", "runtime.ts"),
	source!("ruvo/state", "core/", "state.ts"),
];

/// アプリに必要な部分だけを変換し、依存先と一緒に再利用する。
pub(crate) struct Embedded {
	pub module: Module,
	pub imports: Vec<script::Import>,
}

/// 組み込みの ID なら、最初に参照された時点で診断も含めて一度だけ変換する。
pub(crate) fn lookup(name: &str) -> Option<Result<&'static Embedded, &'static Diagnostics>> {
	if crate::builtins::is_builtin(name) {
		return crate::builtins::lookup(name);
	}

	static CACHE: [OnceLock<Result<Embedded, Diagnostics>>; SDK_SOURCES.len()] =
		[const { OnceLock::new() }; SDK_SOURCES.len()];
	let index = SDK_SOURCES.iter().position(|(id, _, _)| *id == name)?;
	let (id, file, source) = SDK_SOURCES[index];
	let result = CACHE[index].get_or_init(|| {
		// SDK 内の import は組み込み ID だけなのでプロジェクトのルートは不要。
		let compiled = script::compile(Path::new(""), file, source).map_err(Diagnostics)?;

		Ok(Embedded {
			module: Module {
				id: id.to_string(),
				code: compiled.code,
				map: compiled.map,
			},
			imports: compiled.imports,
		})
	});

	Some(result.as_ref())
}
