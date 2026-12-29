// Web のページ (WKWebView) を、画面に重ねる部品にする。ruvo/web-view の WebView が使う。
//
// ページは信用しない。開く行き先はここでも調べ、ページから届く値は文字列のまま TS に渡す。
import Foundation
import WebKit

/// TS から届く部品の値。
private struct WebProps: Decodable {
	let view: Int
	let src: String?
	let html: String?
	let allowedHosts: [String]?
	/// 移る前に TS に聞くか。
	let asks: Bool?
}

private struct WebMessage: Decodable {
	let instance: Int
	/// 設定の `allowHttp`。Engine が付ける。
	let allowHttp: Bool?
	let props: WebProps
}

/// 最後に開いた中身。同じなら開き直さない。
private struct WebContent: Equatable {
	let src: String?
	let html: String?
}

/// TS に知らせる、今のページ。
private struct WebPlace: Equatable {
	let url: String
	let title: String
	let canGoBack: Bool
	let canGoForward: Bool
}

/// ページに `window.ruvo.postMessage` を用意する。値は JSON の文字列にしてから渡す。
private let webBridge = """
	window.ruvo = { postMessage(value) {
		const text = JSON.stringify(value);
		window.webkit.messageHandlers.ruvo.postMessage(text === undefined ? "null" : text);
	} };
	"""

/// WebKit は受け取り手を強く持つので、部品が消えられるように間に挟む。
@MainActor private final class WebMessageRelay: NSObject, WKScriptMessageHandler {
	weak var target: RuvoWebViewBox?

	func userContentController(
		_ userContentController: WKUserContentController, didReceive message: WKScriptMessage
	) {
		target?.receive(message)
	}
}

/// 表示中の部品。TS が付けた番号で選ぶ。
@MainActor private enum WebViews {
	private struct Item {
		weak var box: RuvoWebViewBox?
	}

	private static var items: [Int: Item] = [:]

	static func add(_ box: RuvoWebViewBox, _ id: Int) {
		items = items.filter { $0.value.box != nil }
		items[id] = Item(box: box)
	}

	static func find(_ id: Int?) -> RuvoWebViewBox? {
		return id.flatMap { items[$0]?.box }
	}
}

/// ページ一つと、その変化を TS に知らせる受け口。
@MainActor final class RuvoWebViewBox: NSObject, ViewBox, WKNavigationDelegate, WKUIDelegate {
	private var web: WKWebView?
	private var instance = 0
	private var content: WebContent?
	private var place: WebPlace?
	private var observations: [NSKeyValueObservation] = []
	private var allowHttp = false
	private var hosts: [String]?
	private var asks = false
	/// アプリが指定した URL を開く途中か。その最初の一回は、行き先の制限を掛けない。
	private var isOpening = false
	/// TS の返事を待っている移動。
	private var waiting: [Int: CheckedContinuation<Bool, Never>] = [:]
	private var token = 0

	nonisolated override init() {
		super.init()
	}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(WebMessage.self, from: data) else {
			return web
		}

		let props = message.props
		let next = WebContent(src: props.src, html: props.html)

		instance = message.instance
		allowHttp = message.allowHttp == true
		hosts = props.allowedHosts?.map { $0.lowercased() }
		asks = props.asks == true

		let view = web ?? make(props.view)

		if content != next {
			content = next
			open(next, in: view)
		}

		return view
	}

	private func make(_ id: Int) -> WKWebView {
		let relay = WebMessageRelay()
		let configuration = WKWebViewConfiguration()

		relay.target = self
		configuration.userContentController.add(relay, name: "ruvo")
		configuration.userContentController.addUserScript(
			WKUserScript(source: webBridge, injectionTime: .atDocumentStart, forMainFrameOnly: true)
		)

		let view = WKWebView(frame: .zero, configuration: configuration)

		view.navigationDelegate = self
		view.uiDelegate = self
		#if canImport(UIKit)
		// 位置と大きさは CSS が決めるので、画面の端の余白を足さない。
		view.scrollView.contentInsetAdjustmentBehavior = .never
		#endif
		observations = [
			view.observe(\.url) { [weak self] _, _ in
				MainActor.assumeIsolated { self?.changed() }
			},
			view.observe(\.title) { [weak self] _, _ in
				MainActor.assumeIsolated { self?.changed() }
			},
			view.observe(\.canGoBack) { [weak self] _, _ in
				MainActor.assumeIsolated { self?.changed() }
			},
			view.observe(\.canGoForward) { [weak self] _, _ in
				MainActor.assumeIsolated { self?.changed() }
			},
		]
		web = view
		WebViews.add(self, id)
		emit("ready", true)
		return view
	}

	private func open(_ content: WebContent, in view: WKWebView) {
		isOpening = false

		guard let text = content.src else {
			// 場所を持たないページにして、アプリのファイルやほかのサイトの値に届かないようにする。
			view.loadHTMLString(content.html ?? "", baseURL: nil)
			return
		}

		guard let url = URL(string: text) else {
			return fail(.invalid)
		}

		guard isOpenable(url) else {
			return fail(.denied)
		}

		isOpening = true
		view.load(URLRequest(url: url))
	}

	/// 表示できる種類の URL か。http は設定で許したときだけ。
	private func isOpenable(_ url: URL) -> Bool {
		let scheme = url.scheme?.lowercased()

		return url.host != nil && (scheme == "https" || (scheme == "http" && allowHttp))
	}

	/// アプリが並べたホスト名に合うか。`*.` で始まるものは、その下の名前に合う。
	private func isListed(_ url: URL) -> Bool {
		guard let hosts = hosts else {
			return true
		}

		let name = url.host?.lowercased() ?? ""

		return hosts.contains { item in
			item.hasPrefix("*.") ? name.hasSuffix(item.dropFirst()) : name == item
		}
	}

	private func emit(_ name: String, _ value: Any) {
		Bridge.emit("webView", "v\(instance)_\(name)", value)
	}

	/// TS の DeviceError.code と同じ名前で知らせる。
	private func fail(_ error: NativeError) {
		let code: String

		switch error {
		case .invalid: code = "invalid"
		case .denied: code = "denied"
		case .timeout: code = "timeout"
		default: code = "io"
		}

		emit("error", code)
	}

	private var url: String {
		// 場所を持たないページは、空の文字列にそろえる。
		let text = web?.url?.absoluteString ?? ""

		return text == "about:blank" ? "" : text
	}

	private func changed() {
		guard let web = web else {
			return
		}

		let next = WebPlace(
			url: url, title: web.title ?? "", canGoBack: web.canGoBack, canGoForward: web.canGoForward
		)

		if place == next {
			return
		}

		place = next
		emit("navigate", [
			"url": next.url, "title": next.title,
			"canGoBack": next.canGoBack, "canGoForward": next.canGoForward,
		] as [String: Any])
	}

	/// ページが送った文字列を渡す。上の枠のページだけを受け付ける。
	func receive(_ message: WKScriptMessage) {
		guard message.frameInfo.isMainFrame, let text = message.body as? String else {
			return
		}

		let origin = message.frameInfo.securityOrigin
		let port = origin.port == 0 ? "" : ":\(origin.port)"
		let name = origin.host.isEmpty ? "" : "\(origin.protocol)://\(origin.host)\(port)"

		emit("message", ["data": text, "origin": name])
	}

	// MARK: 行き先の確認

	func webView(
		_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction
	) async -> WKNavigationActionPolicy {
		guard let url = navigationAction.request.url else {
			return .cancel
		}

		// ページの中の枠は、WebKit の規則に任せる。ほかのアプリを開く URL とファイルだけを断る。
		if let frame = navigationAction.targetFrame, !frame.isMainFrame {
			let scheme = url.scheme?.lowercased() ?? ""

			return ["https", "http", "about", "data", "blob"].contains(scheme) ? .allow : .cancel
		}

		// アプリが渡した HTML を開くとき。
		if url.absoluteString == "about:blank" {
			return .allow
		}

		guard isOpenable(url) else {
			return .cancel
		}

		// 転送された先は、次の一回として下の確認を受ける。
		if isOpening {
			isOpening = false
			return .allow
		}

		switch navigationAction.navigationType {
		case .reload, .backForward:
			// 前に許したページに戻る。
			return .allow
		default:
			break
		}

		guard isListed(url) else {
			return .cancel
		}

		if !asks {
			return .allow
		}

		return await ask(url) ? .allow : .cancel
	}

	func webView(
		_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse
	) async -> WKNavigationResponsePolicy {
		// 表示できない種類は、保存せずに止める。
		return navigationResponse.canShowMIMEType ? .allow : .cancel
	}

	/// 移ってよいかを TS に聞く。返事がないまま待ち続けないように、時間が過ぎたら断る。
	private func ask(_ url: URL) async -> Bool {
		token += 1
		let current = token

		return await withCheckedContinuation { continuation in
			waiting[current] = continuation
			emit("link", ["token": current, "url": url.absoluteString] as [String: Any])
			Task { @MainActor [weak self] in
				try? await Task.sleep(nanoseconds: 10_000_000_000)
				self?.decide(current, false)
			}
		}
	}

	/// 返事は一度だけ使う。
	func decide(_ token: Int, _ allow: Bool) {
		waiting.removeValue(forKey: token)?.resume(returning: allow)
	}

	/// 新しい窓を開くリンクは、同じ場所で開く。行き先は load の後にもう一度確かめる。
	func webView(
		_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
		for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures
	) -> WKWebView? {
		if navigationAction.targetFrame == nil {
			webView.load(navigationAction.request)
		}

		return nil
	}

	// MARK: 読み込みの進み具合

	func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
		emit("loadStart", ["url": url])
	}

	func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
		changed()
		emit("load", ["url": url, "title": webView.title ?? ""])
	}

	func webView(
		_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error
	) {
		report(error)
	}

	func webView(
		_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
		withError error: Error
	) {
		report(error)
	}

	func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
		fail(.io)
	}

	private func report(_ error: Error) {
		let found = error as NSError

		// 次の移動や、断った行き先による中断は、失敗ではない。
		if (found.domain == NSURLErrorDomain && found.code == NSURLErrorCancelled)
			|| (found.domain == "WebKitErrorDomain" && found.code == 102)
		{
			return
		}

		let isLate = found.domain == NSURLErrorDomain && found.code == NSURLErrorTimedOut

		fail(isLate ? .timeout : .io)
	}

	// MARK: TS からの操作

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		guard let web = web else {
			return reply.fail(.unavailable)
		}

		switch method {
		case "goBack":
			web.goBack()
		case "goForward":
			web.goForward()
		case "reload":
			// 一度も開けていないページは、初めの指定から開き直す。
			if web.url == nil, let content = content {
				open(content, in: web)
			} else {
				web.reload()
			}
		case "stop":
			web.stopLoading()
		case "decide":
			decide(args.int("token") ?? 0, args.bool("allow") == true)
		case "evaluate":
			guard let code = args.string("code") else {
				return reply.fail(.invalid)
			}

			web.evaluateJavaScript(code) { value, error in
				// ページの中のエラーの文は、信用できない文字なので渡さない。
				if error == nil {
					reply.ok(value)
				} else {
					reply.fail(.invalid)
				}
			}
			return
		default:
			return reply.fail(.invalid)
		}

		reply.ok(nil)
	}
}

/// 表示中のページの操作。
final class WebViewModule: NativeModule {
	let name = "webView"

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		MainActor.assumeIsolated {
			guard let box = WebViews.find(args.int("view")) else {
				return reply.fail(.unavailable)
			}

			box.call(method, args, reply)
		}
	}
}
