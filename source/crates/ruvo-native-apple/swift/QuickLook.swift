// ファイルを OS の標準の画面 (Quick Look) で見せる。ruvo/preview の previewFile が使う。
import QuickLook
import UIKit

/// 見せるファイル一つ。作った後は変わらないので、どのスレッドから読んでもよい。
private final class PreviewItem: NSObject, QLPreviewItem, @unchecked Sendable {
	let previewItemURL: URL?
	let previewItemTitle: String?

	init(_ url: URL, _ title: String?) {
		previewItemURL = url
		previewItemTitle = title
	}
}

/// 開いている画面一つ。閉じたら、写したファイルを消して返事をする。
///
/// Quick Look の受け口は、版によってメインスレッドの指定がない。呼ばれるのはメインスレッドだけ。
@MainActor private final class PreviewScreen: NSObject, QLPreviewControllerDataSource,
	QLPreviewControllerDelegate
{
	static var current: PreviewScreen?

	private nonisolated let item: PreviewItem
	private let folder: URL
	private let reply: Reply
	private weak var controller: QLPreviewController?

	init(_ item: PreviewItem, _ folder: URL, _ reply: Reply) {
		self.item = item
		self.folder = folder
		self.reply = reply
		super.init()
	}

	static func open(_ args: Args, _ reply: Reply) {
		guard current == nil else {
			return reply.fail(.busy)
		}

		guard let name = args.string("name"), !name.isEmpty, !name.hasPrefix("."),
			!name.contains("/"), let text = args.string("data"),
			let data = Data(base64Encoded: text)
		else {
			return reply.fail(.invalid)
		}

		guard let presenter = Bridge.presenter() else {
			return reply.fail(.unavailable)
		}

		// 名前の重なりを避け、終わったときにまとめて消せるように、専用のフォルダーに置く。
		let folder = FileManager.default.temporaryDirectory
			.appendingPathComponent("ruvo-preview-" + UUID().uuidString, isDirectory: true)
		let file = folder.appendingPathComponent(name, isDirectory: false)

		do {
			try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
			try data.write(to: file, options: .completeFileProtection)
		} catch {
			try? FileManager.default.removeItem(at: folder)
			return reply.fail(.io)
		}

		let preview = PreviewScreen(PreviewItem(file, args.string("title")), folder, reply)

		guard QLPreviewController.canPreview(preview.item) else {
			preview.clean()
			return reply.fail(.unavailable)
		}

		preview.show(from: presenter)
	}

	private func show(from presenter: UIViewController) {
		let controller = QLPreviewController()

		PreviewScreen.current = self
		self.controller = controller
		controller.dataSource = self
		controller.delegate = self
		reply.onCancel = { [weak self] in
			MainActor.assumeIsolated { self?.close() }
		}
		presenter.present(controller, animated: true)
	}

	/// 頼んだ側がやめた。
	private func close() {
		controller?.dismiss(animated: true)
		clean()
	}

	private func clean() {
		try? FileManager.default.removeItem(at: folder)

		if PreviewScreen.current === self {
			PreviewScreen.current = nil
		}
	}

	nonisolated func numberOfPreviewItems(in controller: QLPreviewController) -> Int {
		return 1
	}

	nonisolated func previewController(
		_ controller: QLPreviewController, previewItemAt index: Int
	) -> QLPreviewItem {
		return item
	}

	nonisolated func previewControllerDidDismiss(_ controller: QLPreviewController) {
		MainActor.assumeIsolated {
			clean()
			reply.ok(nil)
		}
	}
}

/// プレビューの画面を開く手続き。
final class QuickLookModule: NativeModule {
	let name = "quickLook"

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		guard method == "open" else {
			return reply.fail(.invalid)
		}

		MainActor.assumeIsolated { PreviewScreen.open(args, reply) }
	}
}
