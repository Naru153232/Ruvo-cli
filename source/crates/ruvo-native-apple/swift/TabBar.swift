// SwiftUI の TabView のタブバーを、画面の下に重ねる部品にする。BottomTab と BottomTabs が使う。
// iOS 26 以降の SDK で作ると、OS が Liquid Glass の見た目にする。
import SwiftUI
import UIKit

/// TS から届くタブ一つ。
private struct TabItem: Decodable, Equatable {
	let value: String
	let label: String
	let icon: String?
	let selectedIcon: String?
	let badge: String?
	let disabled: Bool?
}

/// TS から届く部品の値。
private struct TabProps: Decodable {
	let items: [TabItem]
	let selected: String?
	let tint: String?
	let labels: Bool?
}

/// TS の部品が描いた絵柄。`[幅, 高さ, 倍率, RGBA8 の base64]` で届く。
private struct TabPicture: Decodable {
	let width: Int
	let height: Int
	let scale: Double
	let pixels: Data

	init(from decoder: Decoder) throws {
		var list = try decoder.unkeyedContainer()

		width = try list.decode(Int.self)
		height = try list.decode(Int.self)
		scale = try list.decode(Double.self)
		pixels = try list.decode(Data.self)
	}

	/// 色を OS に任せる画像にする。
	var image: UIImage? {
		guard width > 0, height > 0, pixels.count == width * height * 4,
			let provider = CGDataProvider(data: pixels as CFData),
			let made = CGImage(
				width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
				bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
				bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
				provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent
			)
		else {
			return nil
		}

		return UIImage(cgImage: made, scale: CGFloat(scale), orientation: .up)
			.withRenderingMode(.alwaysTemplate)
	}
}

private struct TabMessage: Decodable {
	let instance: Int
	let props: TabProps
	/// 項目ごとに、通常と選択中の順。
	let icons: [TabPicture?]?
}

/// `#rrggbb` を色にする。ほかの形は nil。
private func tabColor(_ text: String?) -> Color? {
	guard let text = text, text.count == 7, text.hasPrefix("#"),
		let value = UInt32(text.dropFirst(), radix: 16)
	else {
		return nil
	}

	return Color(
		red: Double((value >> 16) & 0xff) / 255,
		green: Double((value >> 8) & 0xff) / 255,
		blue: Double(value & 0xff) / 255
	)
}

/// TabView に見せる状態。
@MainActor private final class TabModel: ObservableObject {
	@Published var items: [TabItem] = []
	@Published var images: [UIImage?] = []
	@Published var selected = ""
	@Published var tint: Color?
	@Published var labels = true
	var instance = 0

	/// 押されたタブの値を送る。選び直しも送る。
	func select(_ value: String) {
		if items.contains(where: { $0.value == value && $0.disabled == true }) {
			// 同じ値を入れ直して、TabView の表示を戻す。
			objectWillChange.send()
			return
		}

		selected = value
		Bridge.emit("tabBar", "v\(instance)_select", value)
	}

	/// 絵柄。SF Symbols の名前があれば優先する。
	func image(_ index: Int) -> UIImage? {
		let item = items[index]
		let chosen = item.value == selected

		if let name = (chosen ? item.selectedIcon : nil) ?? item.icon {
			return UIImage(systemName: name)
		}

		let slot = index * 2 + (chosen ? 1 : 0)
		let normal = index * 2

		if slot < images.count, let image = images[slot] {
			return image
		}

		return normal < images.count ? images[normal] : nil
	}
}

/// 中身は Ruvo が描くので、TabView の中身は空にする。
private struct TabsView: View {
	@ObservedObject var model: TabModel

	var body: some View {
		TabView(selection: Binding(get: { model.selected }, set: { model.select($0) })) {
			ForEach(Array(model.items.enumerated()), id: \.element.value) { index, item in
				Color.clear
					.tabItem {
						if let image = model.image(index) {
							Image(uiImage: image)
						}

						if model.labels {
							Text(item.label)
						}
					}
					.badge(item.badge.map { Text($0) })
					.tag(item.value)
			}
		}
		.tint(model.tint)
	}
}

/// TabView を載せる面。タブバー以外の背景を透かし、後ろの Ruvo の画面を見せる。
private final class TabHostView: UIView {
	private let host: UIHostingController<TabsView>

	init(model: TabModel) {
		host = UIHostingController(rootView: TabsView(model: model))
		super.init(frame: .zero)
		backgroundColor = .clear
		host.view.backgroundColor = .clear
		host.view.frame = bounds
		host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
		addSubview(host.view)
	}

	@available(*, unavailable)
	required init?(coder: NSCoder) {
		fatalError("init(coder:) is not supported")
	}

	override func didMoveToWindow() {
		super.didMoveToWindow()

		var next: UIResponder? = self.next

		while let responder = next, !(responder is UIViewController) {
			next = responder.next
		}

		if window != nil, host.parent == nil, let parent = next as? UIViewController {
			parent.addChild(host)
			host.didMove(toParent: parent)
		}

		setNeedsLayout()
	}

	override func layoutSubviews() {
		super.layoutSubviews()
		clear(host.view)

		// TabView の中の面は、後から作られる。
		DispatchQueue.main.async { [weak self] in
			if let self = self {
				self.clear(self.host.view)
			}
		}
	}

	private func clear(_ view: UIView) {
		if view is UITabBar {
			return
		}

		view.backgroundColor = .clear
		view.subviews.forEach(clear)
	}
}

/// タブバー一つと、選択を TS に知らせる受け口。
@MainActor final class RuvoTabBarBox: ViewBox {
	private var view: TabHostView?
	private var model: TabModel?

	nonisolated init() {}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(TabMessage.self, from: data) else {
			return view
		}

		let props = message.props

		let model = self.model ?? TabModel()

		self.model = model
		model.instance = message.instance
		model.items = props.items
		model.images = (message.icons ?? []).map { $0?.image }
		model.selected = props.selected ?? ""
		model.tint = tabColor(props.tint)
		model.labels = props.labels ?? true

		if view == nil {
			view = TabHostView(model: model)
		}

		return view
	}
}
