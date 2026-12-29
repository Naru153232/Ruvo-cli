// PDF (PDFKit) を、画面に重ねる部品にする。ruvo/pdf-view の PdfView が使う。
import Foundation
import PDFKit

/// TS から届く部品の値。
private struct PdfProps: Decodable {
	/// 通信で読む URL。
	let url: String?
	/// `store` で預かった中身の番号。
	let document: Int?
	/// 1 から数えるページ。
	let page: Int
	/// 倍率。nil なら幅に合わせる。
	let scale: Double?
}

private struct PdfMessage: Decodable {
	let instance: Int
	/// 設定の `allowHttp`。Engine が付ける。
	let allowHttp: Bool?
	let props: PdfProps
}

/// 通信で読む PDF の上限。
private let pdfLimit = 100 * 1024 * 1024

/// TS が預けた PDF。画面の外に出て表示が作り直されても、読み直さない。
@MainActor private enum PdfDocuments {
	static var items: [Int: PDFDocument] = [:]
}

/// 読む前に、転送先も https か、許した http かを確かめる。
private final class PdfRedirects: NSObject, URLSessionTaskDelegate {
	let allowHttp: Bool

	init(allowHttp: Bool) {
		self.allowHttp = allowHttp
	}

	func urlSession(
		_ session: URLSession, task: URLSessionTask,
		willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest
	) async -> URLRequest? {
		return isPdfAddress(request.url, allowHttp) ? request : nil
	}
}

private func isPdfAddress(_ url: URL?, _ allowHttp: Bool) -> Bool {
	let scheme = url?.scheme?.lowercased()

	return url?.host != nil && (scheme == "https" || (scheme == "http" && allowHttp))
}

/// 一時ファイルに受け取り、大きさを確かめてから読む。失敗は TS の DeviceError.code と同じ名前。
private func fetchPdf(_ url: URL, _ allowHttp: Bool) async -> (data: Data?, code: String) {
	do {
		let (file, response) = try await URLSession.shared.download(
			for: URLRequest(url: url), delegate: PdfRedirects(allowHttp: allowHttp)
		)

		defer { try? FileManager.default.removeItem(at: file) }

		guard let status = (response as? HTTPURLResponse)?.statusCode,
			(200..<300).contains(status)
		else {
			return (nil, "io")
		}

		let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0

		if size > pdfLimit {
			return (nil, "too_large")
		}

		return (try Data(contentsOf: file), "")
	} catch {
		return (nil, (error as? URLError)?.code == .timedOut ? "timeout" : "io")
	}
}

/// PDF の表示一つと、その変化を TS に知らせる受け口。
@MainActor final class RuvoPdfBox: NSObject, ViewBox {
	private var view: PDFView?
	private var instance = 0
	private var source: String?
	/// 最後に TS が指定したページ。変わったときだけ移る。
	private var given = 0
	/// 今見えていて、TS に知らせたページ。
	private var shown = 0
	/// 開いた直後の移動が終わるまで、ページの変化を知らせない。
	private var settling = false
	private var scale: Double?
	private var loading: Task<Void, Never>?

	nonisolated override init() {
		super.init()
	}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(PdfMessage.self, from: data) else {
			return view
		}

		let props = message.props
		let isNew = view == nil
		let pdf = view ?? make()
		let next = props.url ?? "#\(props.document ?? 0)"

		instance = message.instance

		if source != next {
			source = next
			given = props.page
			open(props, message.allowHttp == true)
		} else if given != props.page {
			given = props.page

			// アプリが onPageChange の値を戻しただけなら、動かさない。
			if given != shown {
				go()
			}
		}

		if isNew || scale != props.scale {
			scale = props.scale
			applyScale()
		}

		return pdf
	}

	private func make() -> PDFView {
		let pdf = PDFView(frame: .zero)

		view = pdf
		NotificationCenter.default.addObserver(
			self, selector: #selector(pageChanged), name: .PDFViewPageChanged, object: pdf
		)
		return pdf
	}

	private func emit(_ name: String, _ value: Any) {
		Bridge.emit("pdf", "v\(instance)_\(name)", value)
	}

	private func open(_ props: PdfProps, _ allowHttp: Bool) {
		loading?.cancel()
		loading = nil
		view?.document = nil

		guard let text = props.url else {
			if let document = PdfDocuments.items[props.document ?? 0] {
				show(document)
			}

			return
		}

		guard let url = URL(string: text), isPdfAddress(url, allowHttp) else {
			return emit("error", "denied")
		}

		loading = Task { [weak self] in
			let found = await fetchPdf(url, allowHttp)

			guard !Task.isCancelled, let self = self else {
				return
			}

			if let data = found.data, let document = PDFDocument(data: data) {
				self.show(document)
			} else {
				self.emit("error", found.data == nil ? found.code : "corrupt")
			}
		}
	}

	private func show(_ document: PDFDocument) {
		settling = true
		view?.document = document
		applyScale()
		// 枠の大きさは、この後にホストが決める。決まってからページへ移る。
		DispatchQueue.main.async { [weak self] in
			guard let self = self, self.view?.document === document else {
				return
			}

			self.applyScale()
			self.go()
			self.settling = false
			self.emit("load", ["pages": document.pageCount])
		}
	}

	/// 範囲の外の指定は、端のページにする。
	private func go() {
		guard let view = view, let document = view.document, document.pageCount > 0 else {
			return
		}

		let index = min(max(given, 1), document.pageCount) - 1

		shown = index + 1

		if let page = document.page(at: index), view.currentPage !== page {
			view.go(to: page)
		}
	}

	private func applyScale() {
		guard let view = view else {
			return
		}

		if let scale = scale {
			view.autoScales = false
			view.scaleFactor = CGFloat(scale)
		} else {
			view.autoScales = true
		}
	}

	@objc private func pageChanged() {
		guard !settling, let page = view?.currentPage, let document = view?.document else {
			return
		}

		let number = document.index(for: page) + 1

		if number != shown {
			shown = number
			emit("pageChange", number)
		}
	}
}

/// TS が読んだ PDF の中身を預かる。
final class PdfModule: NativeModule {
	let name = "pdf"

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		MainActor.assumeIsolated {
			guard let id = args.int("document") else {
				return reply.fail(.invalid)
			}

			switch method {
			case "store":
				guard let text = args.string("data"), let data = Data(base64Encoded: text),
					let document = PDFDocument(data: data)
				else {
					return reply.fail(.corrupt)
				}

				PdfDocuments.items[id] = document
				reply.ok(nil)
			case "release":
				PdfDocuments.items[id] = nil
				reply.ok(nil)
			default:
				reply.fail(.invalid)
			}
		}
	}
}
