//! SDK を compiler に埋め込み、アプリが `node_modules` なしで動くようにする。

use std::path::Path;
use std::sync::OnceLock;

use crate::{Diagnostics, Module, script};

/// モジュール ID、型検査用のファイル名、埋め込んだ TS ソース。雛形と変換で共有する。
pub const SDK_SOURCES: &[(&str, &str, &str)] = &[
	(
		"ruvo",
		"index.ts",
		include_str!("../../../packages/ruvo/src/index.ts"),
	),
	(
		"ruvo/core",
		"core.ts",
		include_str!("../../../packages/ruvo/src/core/core.ts"),
	),
	(
		"ruvo/animation",
		"animation.ts",
		include_str!("../../../packages/ruvo/src/components/animation.ts"),
	),
	(
		"ruvo/app",
		"app.ts",
		include_str!("../../../packages/ruvo/src/core/app.ts"),
	),
	(
		"ruvo/native-event",
		"native-event.ts",
		include_str!("../../../packages/ruvo/src/core/native-event.ts"),
	),
	(
		"ruvo/responder",
		"responder.ts",
		include_str!("../../../packages/ruvo/src/core/responder.ts"),
	),
	(
		"ruvo/history",
		"history.ts",
		include_str!("../../../packages/ruvo/src/navigation/history.ts"),
	),
	(
		"ruvo/navigation",
		"navigation.ts",
		include_str!("../../../packages/ruvo/src/navigation/navigation.ts"),
	),
	(
		"ruvo/router",
		"router.ts",
		include_str!("../../../packages/ruvo/src/navigation/router.ts"),
	),
	(
		"ruvo/restore",
		"restore.ts",
		include_str!("../../../packages/ruvo/src/navigation/restore.ts"),
	),
	(
		"ruvo/routes",
		"routes.ts",
		include_str!("../../../packages/ruvo/src/navigation/routes.ts"),
	),
	(
		"ruvo/native-stack",
		"native-stack.ts",
		include_str!("../../../packages/ruvo/src/navigation/native-stack.ts"),
	),
	(
		"ruvo/operation",
		"operation.ts",
		include_str!("../../../packages/ruvo/src/core/operation.ts"),
	),
	(
		"ruvo/storage-data",
		"storage-data.ts",
		include_str!("../../../packages/ruvo/src/data/storage-data.ts"),
	),
	(
		"ruvo/deadline",
		"deadline.ts",
		include_str!("../../../packages/ruvo/src/core/deadline.ts"),
	),
	(
		"ruvo/network",
		"network.ts",
		include_str!("../../../packages/ruvo/src/data/network.ts"),
	),
	(
		"ruvo/network-data",
		"network-data.ts",
		include_str!("../../../packages/ruvo/src/data/network-data.ts"),
	),
	(
		"ruvo/network-mock",
		"network-mock.ts",
		include_str!("../../../packages/ruvo/src/data/network-mock.ts"),
	),
	(
		"ruvo/network-web",
		"network-web.ts",
		include_str!("../../../packages/ruvo/src/data/network-web.ts"),
	),
	(
		"ruvo/websocket",
		"websocket.ts",
		include_str!("../../../packages/ruvo/src/data/websocket.ts"),
	),
	(
		"ruvo/prompt",
		"prompt.ts",
		include_str!("../../../packages/ruvo/src/components/prompt.ts"),
	),
	(
		"ruvo/secrets",
		"secrets.ts",
		include_str!("../../../packages/ruvo/src/data/secrets.ts"),
	),
	(
		"ruvo/secret-data",
		"secret-data.ts",
		include_str!("../../../packages/ruvo/src/data/secret-data.ts"),
	),
	(
		"ruvo/secret-mock",
		"secret-mock.ts",
		include_str!("../../../packages/ruvo/src/data/secret-mock.ts"),
	),
	(
		"ruvo/biometrics",
		"biometrics.ts",
		include_str!("../../../packages/ruvo/src/device/biometrics.ts"),
	),
	(
		"ruvo/biometric-data",
		"biometric-data.ts",
		include_str!("../../../packages/ruvo/src/device/biometric-data.ts"),
	),
	(
		"ruvo/biometric-mock",
		"biometric-mock.ts",
		include_str!("../../../packages/ruvo/src/device/biometric-mock.ts"),
	),
	(
		"ruvo/file-picker",
		"file-picker.ts",
		include_str!("../../../packages/ruvo/src/data/file-picker.ts"),
	),
	(
		"ruvo/file-picker-data",
		"file-picker-data.ts",
		include_str!("../../../packages/ruvo/src/data/file-picker-data.ts"),
	),
	(
		"ruvo/file-picker-mock",
		"file-picker-mock.ts",
		include_str!("../../../packages/ruvo/src/data/file-picker-mock.ts"),
	),
	(
		"ruvo/share",
		"share.ts",
		include_str!("../../../packages/ruvo/src/data/share.ts"),
	),
	(
		"ruvo/share-data",
		"share-data.ts",
		include_str!("../../../packages/ruvo/src/data/share-data.ts"),
	),
	(
		"ruvo/share-mock",
		"share-mock.ts",
		include_str!("../../../packages/ruvo/src/data/share-mock.ts"),
	),
	(
		"ruvo/device",
		"device.ts",
		include_str!("../../../packages/ruvo/src/device/device.ts"),
	),
	(
		"ruvo/storage",
		"storage.ts",
		include_str!("../../../packages/ruvo/src/data/storage.ts"),
	),
	(
		"ruvo/media",
		"media.ts",
		include_str!("../../../packages/ruvo/src/components/media.ts"),
	),
	(
		"ruvo/audio",
		"audio.ts",
		include_str!("../../../packages/ruvo/src/components/audio.ts"),
	),
	(
		"ruvo/video",
		"video.ts",
		include_str!("../../../packages/ruvo/src/components/video.ts"),
	),
	(
		"ruvo/location",
		"location.ts",
		include_str!("../../../packages/ruvo/src/device/location.ts"),
	),
	(
		"ruvo/location-data",
		"location-data.ts",
		include_str!("../../../packages/ruvo/src/device/location-data.ts"),
	),
	(
		"ruvo/location-web",
		"location-web.ts",
		include_str!("../../../packages/ruvo/src/device/location-web.ts"),
	),
	(
		"ruvo/location-mock",
		"location-mock.ts",
		include_str!("../../../packages/ruvo/src/device/location-mock.ts"),
	),
	(
		"ruvo/camera",
		"camera.ts",
		include_str!("../../../packages/ruvo/src/device/camera.ts"),
	),
	(
		"ruvo/camera-mock",
		"camera-mock.ts",
		include_str!("../../../packages/ruvo/src/device/camera-mock.ts"),
	),
	(
		"ruvo/camera-size",
		"camera-size.ts",
		include_str!("../../../packages/ruvo/src/device/camera-size.ts"),
	),
	(
		"ruvo/camera-web",
		"camera-web.ts",
		include_str!("../../../packages/ruvo/src/device/camera-web.ts"),
	),
	(
		"ruvo/clipboard-mock",
		"clipboard-mock.ts",
		include_str!("../../../packages/ruvo/src/data/clipboard-mock.ts"),
	),
	(
		"ruvo/clipboard",
		"clipboard.ts",
		include_str!("../../../packages/ruvo/src/data/clipboard.ts"),
	),
	(
		"ruvo/environment",
		"environment.ts",
		include_str!("../../../packages/ruvo/src/core/environment.ts"),
	),
	(
		"ruvo/haptics",
		"haptics.ts",
		include_str!("../../../packages/ruvo/src/device/haptics.ts"),
	),
	(
		"ruvo/menu",
		"menu.ts",
		include_str!("../../../packages/ruvo/src/components/menu.ts"),
	),
	(
		"ruvo/window",
		"window.ts",
		include_str!("../../../packages/ruvo/src/device/window.ts"),
	),
	(
		"ruvo/settings",
		"settings.ts",
		include_str!("../../../packages/ruvo/src/device/settings.ts"),
	),
	(
		"ruvo/screen",
		"screen.ts",
		include_str!("../../../packages/ruvo/src/device/screen.ts"),
	),
	(
		"ruvo/notification-data",
		"notification-data.ts",
		include_str!("../../../packages/ruvo/src/device/notification-data.ts"),
	),
	(
		"ruvo/notifications",
		"notifications.ts",
		include_str!("../../../packages/ruvo/src/device/notifications.ts"),
	),
	(
		"ruvo/notification-mock",
		"notification-mock.ts",
		include_str!("../../../packages/ruvo/src/device/notification-mock.ts"),
	),
	(
		"ruvo/widgets",
		"widgets.ts",
		include_str!("../../../packages/ruvo/src/device/widgets.ts"),
	),
	(
		"ruvo/native",
		"native.ts",
		include_str!("../../../packages/ruvo/src/device/native.ts"),
	),
	(
		"ruvo/contacts",
		"contacts.ts",
		include_str!("../../../packages/ruvo/src/device/contacts.ts"),
	),
	(
		"ruvo/calendar",
		"calendar.ts",
		include_str!("../../../packages/ruvo/src/device/calendar.ts"),
	),
	(
		"ruvo/photos",
		"photos.ts",
		include_str!("../../../packages/ruvo/src/device/photos.ts"),
	),
	(
		"ruvo/photos-web",
		"photos-web.ts",
		include_str!("../../../packages/ruvo/src/device/photos-web.ts"),
	),
	(
		"ruvo/motion",
		"motion.ts",
		include_str!("../../../packages/ruvo/src/device/motion.ts"),
	),
	(
		"ruvo/live-activities",
		"live-activities.ts",
		include_str!("../../../packages/ruvo/src/device/live-activities.ts"),
	),
	(
		"ruvo/purchases",
		"purchases.ts",
		include_str!("../../../packages/ruvo/src/device/purchases.ts"),
	),
	(
		"ruvo/app-review",
		"app-review.ts",
		include_str!("../../../packages/ruvo/src/device/app-review.ts"),
	),
	(
		"ruvo/system",
		"system.ts",
		include_str!("../../../packages/ruvo/src/device/system.ts"),
	),
	(
		"ruvo/system-web",
		"system-web.ts",
		include_str!("../../../packages/ruvo/src/device/system-web.ts"),
	),
	(
		"ruvo/events",
		"events.ts",
		include_str!("../../../packages/ruvo/src/device/events.ts"),
	),
	(
		"ruvo/events-web",
		"events-web.ts",
		include_str!("../../../packages/ruvo/src/device/events-web.ts"),
	),
	(
		"ruvo/bottom-tabs",
		"bottom-tabs.ts",
		include_str!("../../../packages/ruvo/src/components/bottom-tabs.ts"),
	),
	(
		"ruvo/bottom-tab",
		"bottom-tab.ts",
		include_str!("../../../packages/ruvo/src/components/bottom-tab.ts"),
	),
	(
		"ruvo/tab",
		"tab.ts",
		include_str!("../../../packages/ruvo/src/components/tab.ts"),
	),
	(
		"ruvo/tab-items",
		"tab-items.ts",
		include_str!("../../../packages/ruvo/src/components/tab-items.ts"),
	),
	(
		"ruvo/symbol-view",
		"symbol-view.ts",
		include_str!("../../../packages/ruvo/src/components/symbol-view.ts"),
	),
	(
		"ruvo/web-view",
		"web-view.ts",
		include_str!("../../../packages/ruvo/src/components/web-view.ts"),
	),
	(
		"ruvo/web-view-web",
		"web-view-web.ts",
		include_str!("../../../packages/ruvo/src/components/web-view-web.ts"),
	),
	(
		"ruvo/map",
		"map.ts",
		include_str!("../../../packages/ruvo/src/components/map.ts"),
	),
	(
		"ruvo/map-tiles",
		"map-tiles.ts",
		include_str!("../../../packages/ruvo/src/components/map-tiles.ts"),
	),
	(
		"ruvo/pdf-view",
		"pdf-view.ts",
		include_str!("../../../packages/ruvo/src/components/pdf-view.ts"),
	),
	(
		"ruvo/pdf-view-web",
		"pdf-view-web.ts",
		include_str!("../../../packages/ruvo/src/components/pdf-view-web.ts"),
	),
	(
		"ruvo/document-data",
		"document-data.ts",
		include_str!("../../../packages/ruvo/src/data/document-data.ts"),
	),
	(
		"ruvo/preview",
		"preview.ts",
		include_str!("../../../packages/ruvo/src/device/preview.ts"),
	),
	(
		"ruvo/apple-sign-in",
		"apple-sign-in.ts",
		include_str!("../../../packages/ruvo/src/device/apple-sign-in.ts"),
	),
	(
		"ruvo/glass-panel",
		"glass-panel.ts",
		include_str!("../../../packages/ruvo/src/components/glass-panel.ts"),
	),
	(
		"ruvo/native-tabs",
		"native-tabs.ts",
		include_str!("../../../packages/ruvo/src/components/native-tabs.ts"),
	),
	(
		"ruvo/windows",
		"windows.ts",
		include_str!("../../../packages/ruvo/src/device/windows.ts"),
	),
	(
		"ruvo/windows-os",
		"windows-os.ts",
		include_str!("../../../packages/ruvo/src/device/windows-os.ts"),
	),
	(
		"ruvo/mac-os",
		"mac-os.ts",
		include_str!("../../../packages/ruvo/src/device/mac-os.ts"),
	),
	(
		"ruvo/testing",
		"testing.ts",
		include_str!("../../../packages/ruvo/src/testing.ts"),
	),
	(
		"ruvo/background-tasks",
		"background-tasks.ts",
		include_str!("../../../packages/ruvo/src/device/background-tasks.ts"),
	),
	(
		"ruvo/push",
		"push.ts",
		include_str!("../../../packages/ruvo/src/device/push.ts"),
	),
	(
		"ruvo/file-data",
		"file-data.ts",
		include_str!("../../../packages/ruvo/src/data/file-data.ts"),
	),
	(
		"ruvo/file-web",
		"file-web.ts",
		include_str!("../../../packages/ruvo/src/data/file-web.ts"),
	),
	(
		"ruvo/files",
		"files.ts",
		include_str!("../../../packages/ruvo/src/data/files.ts"),
	),
	(
		"ruvo/react",
		"react.ts",
		include_str!("../../../packages/ruvo/src/react.ts"),
	),
	(
		"ruvo/solid",
		"solid.ts",
		include_str!("../../../packages/ruvo/src/solid.ts"),
	),
	(
		"ruvo/solid-store",
		"solid-store.ts",
		include_str!("../../../packages/ruvo/src/solid-store.ts"),
	),
	(
		"ruvo/react-native",
		"react-native.ts",
		include_str!("../../../packages/ruvo/src/compat/react-native.ts"),
	),
	(
		"ruvo/rn-style",
		"rn-style.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-style.ts"),
	),
	(
		"ruvo/rn-api",
		"rn-api.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-api.ts"),
	),
	(
		"ruvo/rn-components",
		"rn-components.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-components.ts"),
	),
	(
		"ruvo/rn-controls",
		"rn-controls.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-controls.ts"),
	),
	(
		"ruvo/rn-scroll",
		"rn-scroll.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-scroll.ts"),
	),
	(
		"ruvo/rn-lists",
		"rn-lists.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-lists.ts"),
	),
	(
		"ruvo/rn-dialogs",
		"rn-dialogs.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-dialogs.ts"),
	),
	(
		"ruvo/rn-device",
		"rn-device.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-device.ts"),
	),
	(
		"ruvo/rn-animated",
		"rn-animated.ts",
		include_str!("../../../packages/ruvo/src/compat/rn-animated.ts"),
	),
	(
		"ruvo/compat-safe-area",
		"compat-safe-area.ts",
		include_str!("../../../packages/ruvo/src/compat/compat-safe-area.ts"),
	),
	(
		"ruvo/compat-svg",
		"compat-svg.ts",
		include_str!("../../../packages/ruvo/src/compat/compat-svg.ts"),
	),
	(
		"ruvo/compat-async-storage",
		"compat-async-storage.ts",
		include_str!("../../../packages/ruvo/src/compat/compat-async-storage.ts"),
	),
	(
		"ruvo/compat-linear-gradient",
		"compat-linear-gradient.ts",
		include_str!("../../../packages/ruvo/src/compat/compat-linear-gradient.ts"),
	),
	(
		"ruvo/jsx-runtime",
		"jsx-runtime.ts",
		include_str!("../../../packages/ruvo/src/jsx-runtime.ts"),
	),
	(
		"ruvo/markdown",
		"markdown.ts",
		include_str!("../../../packages/ruvo/src/markdown/markdown.ts"),
	),
	(
		"ruvo/markdown-parser",
		"markdown-parser.ts",
		include_str!("../../../packages/ruvo/src/markdown/markdown-parser.ts"),
	),
	(
		"ruvo/markdown-entities",
		"markdown-entities.ts",
		include_str!("../../../packages/ruvo/src/markdown/markdown-entities.ts"),
	),
	(
		"ruvo/markdown-html",
		"markdown-html.ts",
		include_str!("../../../packages/ruvo/src/markdown/markdown-html.ts"),
	),
	(
		"ruvo/markdown-highlight",
		"markdown-highlight.ts",
		include_str!("../../../packages/ruvo/src/markdown/markdown-highlight.ts"),
	),
	(
		"ruvo/section-list",
		"section-list.ts",
		include_str!("../../../packages/ruvo/src/components/section-list.ts"),
	),
	(
		"ruvo/pressable",
		"pressable.ts",
		include_str!("../../../packages/ruvo/src/components/pressable.ts"),
	),
	(
		"ruvo/touchable",
		"touchable.ts",
		include_str!("../../../packages/ruvo/src/components/touchable.ts"),
	),
	(
		"ruvo/pan-responder",
		"pan-responder.ts",
		include_str!("../../../packages/ruvo/src/core/pan-responder.ts"),
	),
	(
		"ruvo/image",
		"image.ts",
		include_str!("../../../packages/ruvo/src/components/image.ts"),
	),
	(
		"ruvo/canvas",
		"canvas.ts",
		include_str!("../../../packages/ruvo/src/components/canvas.ts"),
	),
	(
		"ruvo/controls",
		"controls.ts",
		include_str!("../../../packages/ruvo/src/components/controls.ts"),
	),
	(
		"ruvo/form",
		"form.ts",
		include_str!("../../../packages/ruvo/src/components/form.ts"),
	),
	(
		"ruvo/locale",
		"locale.ts",
		include_str!("../../../packages/ruvo/src/i18n/locale.ts"),
	),
	(
		"ruvo/messages",
		"messages.ts",
		include_str!("../../../packages/ruvo/src/i18n/messages.ts"),
	),
	(
		"ruvo/format",
		"format.ts",
		include_str!("../../../packages/ruvo/src/i18n/format.ts"),
	),
	(
		"ruvo/i18n",
		"i18n.ts",
		include_str!("../../../packages/ruvo/src/i18n/i18n.ts"),
	),
	(
		"ruvo/theme",
		"theme.ts",
		include_str!("../../../packages/ruvo/src/components/theme.ts"),
	),
	(
		"ruvo/resource",
		"resource.ts",
		include_str!("../../../packages/ruvo/src/core/resource.ts"),
	),
	(
		"ruvo/suspense",
		"suspense.ts",
		include_str!("../../../packages/ruvo/src/core/suspense.ts"),
	),
	(
		"ruvo/persisted",
		"persisted.ts",
		include_str!("../../../packages/ruvo/src/core/persisted.ts"),
	),
	(
		"ruvo/native-control",
		"native-control.ts",
		include_str!("../../../packages/ruvo/src/components/native-control.ts"),
	),
	(
		"ruvo/choice-controls",
		"choice-controls.ts",
		include_str!("../../../packages/ruvo/src/components/choice-controls.ts"),
	),
	(
		"ruvo/timer",
		"timer.ts",
		include_str!("../../../packages/ruvo/src/components/timer.ts"),
	),
	(
		"ruvo/bottom-sheet",
		"bottom-sheet.ts",
		include_str!("../../../packages/ruvo/src/components/bottom-sheet.ts"),
	),
	(
		"ruvo/swipe-actions",
		"swipe-actions.ts",
		include_str!("../../../packages/ruvo/src/components/swipe-actions.ts"),
	),
	(
		"ruvo/popover",
		"popover.ts",
		include_str!("../../../packages/ruvo/src/components/popover.ts"),
	),
	(
		"ruvo/label",
		"label.ts",
		include_str!("../../../packages/ruvo/src/components/label.ts"),
	),
	(
		"ruvo/share-link",
		"share-link.ts",
		include_str!("../../../packages/ruvo/src/components/share-link.ts"),
	),
	(
		"ruvo/form-section",
		"form-section.ts",
		include_str!("../../../packages/ruvo/src/components/form-section.ts"),
	),
	(
		"ruvo/toolbar",
		"toolbar.ts",
		include_str!("../../../packages/ruvo/src/components/toolbar.ts"),
	),
	(
		"ruvo/tree-view",
		"tree-view.ts",
		include_str!("../../../packages/ruvo/src/components/tree-view.ts"),
	),
	(
		"ruvo/data-table",
		"data-table.ts",
		include_str!("../../../packages/ruvo/src/components/data-table.ts"),
	),
	(
		"ruvo/split-view",
		"split-view.ts",
		include_str!("../../../packages/ruvo/src/components/split-view.ts"),
	),
	(
		"ruvo/view-that-fits",
		"view-that-fits.ts",
		include_str!("../../../packages/ruvo/src/components/view-that-fits.ts"),
	),
	(
		"ruvo/timeline-view",
		"timeline-view.ts",
		include_str!("../../../packages/ruvo/src/components/timeline-view.ts"),
	),
	(
		"ruvo/reorderable-list",
		"reorderable-list.ts",
		include_str!("../../../packages/ruvo/src/components/reorderable-list.ts"),
	),
	(
		"ruvo/chart",
		"chart.ts",
		include_str!("../../../packages/ruvo/src/components/chart.ts"),
	),
	(
		"ruvo/chart-shapes",
		"chart-shapes.ts",
		include_str!("../../../packages/ruvo/src/components/chart-shapes.ts"),
	),
	(
		"ruvo/pager",
		"pager.ts",
		include_str!("../../../packages/ruvo/src/components/pager.ts"),
	),
	(
		"ruvo/display",
		"display.ts",
		include_str!("../../../packages/ruvo/src/components/display.ts"),
	),
	(
		"ruvo/native-dialog",
		"native-dialog.ts",
		include_str!("../../../packages/ruvo/src/components/native-dialog.ts"),
	),
	(
		"ruvo/feedback",
		"feedback.ts",
		include_str!("../../../packages/ruvo/src/components/feedback.ts"),
	),
	(
		"ruvo/linking",
		"linking.ts",
		include_str!("../../../packages/ruvo/src/navigation/linking.ts"),
	),
	(
		"ruvo/database",
		"database.ts",
		include_str!("../../../packages/ruvo/src/data/database.ts"),
	),
	(
		"ruvo/refresh",
		"refresh.ts",
		include_str!("../../../packages/ruvo/src/components/refresh.ts"),
	),
	(
		"ruvo/animated",
		"animated.ts",
		include_str!("../../../packages/ruvo/src/components/animated.ts"),
	),
	(
		"ruvo/modal-events",
		"modal-events.ts",
		include_str!("../../../packages/ruvo/src/components/modal-events.ts"),
	),
	(
		"ruvo/overlay",
		"overlay.ts",
		include_str!("../../../packages/ruvo/src/components/overlay.ts"),
	),
	(
		"ruvo/context-menu",
		"context-menu.ts",
		include_str!("../../../packages/ruvo/src/components/context-menu.ts"),
	),
	(
		"ruvo/month-grid",
		"month-grid.ts",
		include_str!("../../../packages/ruvo/src/components/month-grid.ts"),
	),
	(
		"ruvo/wheel-picker",
		"wheel-picker.ts",
		include_str!("../../../packages/ruvo/src/components/wheel-picker.ts"),
	),
	(
		"ruvo/date-display",
		"date-display.ts",
		include_str!("../../../packages/ruvo/src/components/date-display.ts"),
	),
	(
		"ruvo/date-time-picker",
		"date-time-picker.ts",
		include_str!("../../../packages/ruvo/src/components/date-time-picker.ts"),
	),
	(
		"ruvo/color-value",
		"color-value.ts",
		include_str!("../../../packages/ruvo/src/components/color-value.ts"),
	),
	(
		"ruvo/color-picker",
		"color-picker.ts",
		include_str!("../../../packages/ruvo/src/components/color-picker.ts"),
	),
	(
		"ruvo/gauge",
		"gauge.ts",
		include_str!("../../../packages/ruvo/src/components/gauge.ts"),
	),
	(
		"ruvo/rating",
		"rating.ts",
		include_str!("../../../packages/ruvo/src/components/rating.ts"),
	),
	(
		"ruvo/combo-box",
		"combo-box.ts",
		include_str!("../../../packages/ruvo/src/components/combo-box.ts"),
	),
	(
		"ruvo/system-button",
		"system-button.ts",
		include_str!("../../../packages/ruvo/src/components/system-button.ts"),
	),
	(
		"ruvo/paste-button",
		"paste-button.ts",
		include_str!("../../../packages/ruvo/src/components/paste-button.ts"),
	),
	(
		"ruvo/picker",
		"picker.ts",
		include_str!("../../../packages/ruvo/src/components/picker.ts"),
	),
	(
		"ruvo/list",
		"list.ts",
		include_str!("../../../packages/ruvo/src/components/list.ts"),
	),
	(
		"ruvo/app-info",
		"app-info.ts",
		include_str!("../../../packages/ruvo/src/device/app-info.ts"),
	),
	(
		"ruvo/splash",
		"splash.ts",
		include_str!("../../../packages/ruvo/src/components/splash.ts"),
	),
	(
		"ruvo/layout",
		"layout.ts",
		include_str!("../../../packages/ruvo/src/components/layout.ts"),
	),
	(
		"ruvo/props",
		"props.ts",
		include_str!("../../../packages/ruvo/src/core/props.ts"),
	),
	(
		"ruvo/reactive",
		"reactive.ts",
		include_str!("../../../packages/ruvo/src/core/reactive.ts"),
	),
	(
		"ruvo/references",
		"references.ts",
		include_str!("../../../packages/ruvo/src/core/references.ts"),
	),
	(
		"ruvo/render",
		"render.ts",
		include_str!("../../../packages/ruvo/src/core/render.ts"),
	),
	(
		"ruvo/render-pass",
		"render-pass.ts",
		include_str!("../../../packages/ruvo/src/core/render-pass.ts"),
	),
	(
		"ruvo/runtime",
		"runtime.ts",
		include_str!("../../../packages/ruvo/src/core/runtime.ts"),
	),
	(
		"ruvo/state",
		"state.ts",
		include_str!("../../../packages/ruvo/src/core/state.ts"),
	),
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

/// SDK で副作用と公開名を確認済みの窓口だけ、実装のモジュールへ振り分ける。
fn implementation(
	source: &str,
	name: &oxc::ast::ast::ImportDeclarationSpecifier<'_>,
) -> Option<&'static str> {
	use oxc::ast::ast::ImportDeclarationSpecifier::ImportSpecifier;
	let ImportSpecifier(item) = name else {
		return None;
	};

	match (source, crate::module::name_of(&item.imported).as_str()) {
		("ruvo", "animate" | "spring") => Some("ruvo/animation"),
		("ruvo", "Canvas") => Some("ruvo/canvas"),
		("ruvo", "createForm") => Some("ruvo/form"),
		("ruvo", "Linking") => Some("ruvo/linking"),
		("ruvo", "Markdown" | "parseMarkdown") => Some("ruvo/markdown"),
		("ruvo", "openDatabase") => Some("ruvo/database"),
		("ruvo", "RefreshView") => Some("ruvo/refresh"),
		("ruvo", "createI18n" | "systemLocale") => Some("ruvo/i18n"),
		("ruvo", "localeDirection") => Some("ruvo/locale"),
		("ruvo", "createTheme") => Some("ruvo/theme"),
		("ruvo", "useResource") => Some("ruvo/resource"),
		("ruvo", "createResource" | "lazy") => Some("ruvo/suspense"),
		("ruvo", "persisted") => Some("ruvo/persisted"),
		(
			"ruvo",
			"ActionSheet" | "Alert" | "alertDialog" | "confirmDialog" | "FeedbackHost"
			| "promptDialog" | "showToast",
		) => Some("ruvo/feedback"),
		("ruvo", "ContextMenu" | "MenuButton") => Some("ruvo/context-menu"),
		("ruvo", "BottomSheet") => Some("ruvo/bottom-sheet"),
		("ruvo", "SwipeActions") => Some("ruvo/swipe-actions"),
		("ruvo", "Popover" | "Tooltip") => Some("ruvo/popover"),
		("ruvo", "Pager") => Some("ruvo/pager"),
		("ruvo", "Label" | "Link") => Some("ruvo/label"),
		("ruvo", "FormSection" | "LabeledContent" | "GroupBox") => Some("ruvo/form-section"),
		("ruvo", "Toolbar" | "ControlGroup" | "EmptyState") => Some("ruvo/toolbar"),
		("ruvo", "TreeView") => Some("ruvo/tree-view"),
		("ruvo", "DataTable") => Some("ruvo/data-table"),
		("ruvo", "SplitView") => Some("ruvo/split-view"),
		("ruvo", "ViewThatFits") => Some("ruvo/view-that-fits"),
		("ruvo", "TimelineView") => Some("ruvo/timeline-view"),
		("ruvo", "ReorderableList" | "moveItem") => Some("ruvo/reorderable-list"),
		("ruvo", "Chart") => Some("ruvo/chart"),
		(
			"ruvo",
			"Accordion" | "Avatar" | "Badge" | "Card" | "Chip" | "FloatingButton" | "SearchBar",
		) => Some("ruvo/display"),
		("ruvo", "SectionList") => Some("ruvo/section-list"),
		("ruvo", "Pressable") => Some("ruvo/pressable"),
		("ruvo", "TouchableOpacity" | "TouchableHighlight") => Some("ruvo/touchable"),
		("ruvo", "PanResponder") => Some("ruvo/pan-responder"),
		("ruvo", "GlassPanel") => Some("ruvo/glass-panel"),
		("ruvo", "BottomTab") => Some("ruvo/bottom-tab"),
		("ruvo", "Tab") => Some("ruvo/tab"),
		("ruvo", "SymbolView") => Some("ruvo/symbol-view"),
		("ruvo", "isSymbolAvailable") => Some("ruvo/symbol-view"),
		("ruvo", "VirtualList") => Some("ruvo/list"),
		(
			"ruvo",
			"__ruvoStart" | "getViewport" | "onAppEvent" | "render" | "useViewport" | "Fragment"
			| "createElement" | "ErrorBoundary" | "Suspense" | "batch" | "computed" | "effect"
			| "state" | "useEffect" | "useState" | "createContext" | "useContext" | "useRef"
			| "useMemo" | "useCallback" | "useReducer" | "View" | "Text" | "Button" | "Input"
			| "TextArea" | "Image" | "ImageBackground",
		) => Some("ruvo/core"),
		(
			"ruvo",
			"Column"
			| "Container"
			| "Divider"
			| "GlassContainer"
			| "GlassView"
			| "Grid"
			| "KeyboardAvoidingView"
			| "List"
			| "Row"
			| "SafeAreaView"
			| "ScrollView"
			| "Spacer"
			| "Stack",
		) => Some("ruvo/layout"),
		(
			"ruvo",
			"Checkbox" | "Icon" | "Progress" | "Radio" | "Skeleton" | "Slider" | "Spinner"
			| "Switch",
		) => Some("ruvo/controls"),
		("ruvo", "PageControl" | "SegmentedControl" | "Stepper") => Some("ruvo/choice-controls"),
		("ruvo", "Dialog" | "Drawer" | "Modal" | "Sheet") => Some("ruvo/overlay"),
		("ruvo", "SplashView") => Some("ruvo/splash"),
		("ruvo", "Animated") => Some("ruvo/animated"),
		("ruvo", "DatePicker" | "Select" | "Tabs" | "TimePicker") => Some("ruvo/picker"),
		("ruvo", "DateTimePicker" | "MultiDatePicker") => Some("ruvo/date-time-picker"),
		("ruvo", "WheelPicker") => Some("ruvo/wheel-picker"),
		("ruvo", "ColorPicker") => Some("ruvo/color-picker"),
		("ruvo", "Gauge") => Some("ruvo/gauge"),
		("ruvo", "Rating") => Some("ruvo/rating"),
		("ruvo", "ComboBox") => Some("ruvo/combo-box"),
		("ruvo", "SystemButton") => Some("ruvo/system-button"),
		("ruvo", "PasteButton") => Some("ruvo/paste-button"),
		("ruvo", "OS" | "Platform")
		| ("ruvo/device", "AppState" | "OS" | "Platform" | "Keyboard" | "SystemTheme") => {
			Some("ruvo/environment")
		}
		("ruvo/device", "DeviceError") => Some("ruvo/operation"),
		("ruvo/device", "Location") => Some("ruvo/location"),
		("ruvo/device", "Network") => Some("ruvo/network"),
		("ruvo/device", "SecureStorage") => Some("ruvo/secrets"),
		("ruvo/device", "Biometrics") => Some("ruvo/biometrics"),
		("ruvo/device", "Share") => Some("ruvo/share"),
		("ruvo/device", "FilePicker") => Some("ruvo/file-picker"),
		("ruvo/device", "Audio") => Some("ruvo/audio"),
		("ruvo/device", "Camera") => Some("ruvo/camera"),
		("ruvo/device", "Clipboard") => Some("ruvo/clipboard"),
		("ruvo/device", "Haptics") => Some("ruvo/haptics"),
		("ruvo/device", "Screen") => Some("ruvo/screen"),
		("ruvo/device", "Window") => Some("ruvo/window"),
		("ruvo/device", "MenuBar") => Some("ruvo/menu"),
		("ruvo/device", "FileSystem" | "createMemoryFileSystem") => Some("ruvo/files"),
		("react-native" | "ruvo/react-native", "StyleSheet") => Some("ruvo/rn-style"),
		(
			"react-native" | "ruvo/react-native",
			"Platform"
			| "Dimensions"
			| "useWindowDimensions"
			| "PixelRatio"
			| "Appearance"
			| "useColorScheme"
			| "AppState"
			| "Keyboard"
			| "I18nManager"
			| "InteractionManager"
			| "LogBox"
			| "NativeModules"
			| "TurboModuleRegistry"
			| "unstable_batchedUpdates",
		) => Some("ruvo/rn-api"),
		(
			"react-native" | "ruvo/react-native",
			"View"
			| "Text"
			| "TextInput"
			| "Image"
			| "ImageBackground"
			| "Pressable"
			| "TouchableOpacity"
			| "TouchableHighlight"
			| "TouchableWithoutFeedback"
			| "TouchableNativeFeedback"
			| "Button"
			| "SafeAreaView"
			| "KeyboardAvoidingView"
			| "PanResponder",
		) => Some("ruvo/rn-components"),
		("react-native" | "ruvo/react-native", "Switch" | "ActivityIndicator" | "StatusBar") => {
			Some("ruvo/rn-controls")
		}
		("react-native" | "ruvo/react-native", "ScrollView" | "RefreshControl") => {
			Some("ruvo/rn-scroll")
		}
		("react-native" | "ruvo/react-native", "FlatList" | "SectionList") => Some("ruvo/rn-lists"),
		("react-native" | "ruvo/react-native", "Modal" | "Alert" | "FeedbackHost") => {
			Some("ruvo/rn-dialogs")
		}
		("react-native" | "ruvo/react-native", "Linking" | "Share") => Some("ruvo/rn-device"),
		("react-native" | "ruvo/react-native", "Animated" | "Easing" | "useAnimatedValue") => {
			Some("ruvo/rn-animated")
		}
		_ => None,
	}
}

/// 型を取り除いた後の名前付き import を実装ごとに分ける。
/// 名前空間、未知の公開名、再公開では元のモジュールを残す。
pub(crate) fn split_imports<'a>(
	allocator: &'a oxc::allocator::Allocator,
	program: &mut oxc::ast::ast::Program<'a>,
) {
	use oxc::allocator::{CloneIn, Vec as ArenaVec};
	use oxc::ast::ast::Statement;
	let candidate = |s: &Statement| {
		matches!(s, Statement::ImportDeclaration(import)
		if matches!(
				import.source.value.as_str(),
				Some("ruvo" | "ruvo/device" | "react-native" | "ruvo/react-native")
			)
			&& import.with_clause.is_none())
	};

	if !program.body.iter().any(candidate) {
		return;
	}

	let new_body = ArenaVec::with_capacity_in(program.body.len(), &allocator);

	for statement in std::mem::replace(&mut program.body, new_body) {
		if candidate(&statement)
			&& let Statement::ImportDeclaration(import) = &statement
			&& let Some(source) = import.source.value.as_str()
			&& let Some(items) = &import.specifiers
			&& !items.is_empty()
			&& let Some(targets) = items
				.iter()
				.map(|item| implementation(source, item))
				.collect::<Option<Vec<_>>>()
		{
			// 画面の接続は従来どおり補間の前に一度行う。補間だけを使う場合も必要。
			let mut used = Vec::new();
			let init = (source == "ruvo").then_some("ruvo/core");

			for target in init.into_iter().chain(targets) {
				if used.contains(&target) {
					continue;
				}

				used.push(target);
				let mut part = import.clone_in(allocator);

				part.source.value = target.into();
				part.source.raw = None;

				if let Some(names) = &mut part.specifiers {
					names.retain(|item| implementation(source, item) == Some(target));

					if names.is_empty() {
						part.specifiers = None;
					}
				}

				program.body.push(Statement::ImportDeclaration(part));
			}
		} else {
			program.body.push(statement);
		}
	}
}
