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
	let role: String?
}

/// TS から届く部品の値。
private struct TabProps: Decodable {
	let items: [TabItem]
	let selected: String?
	let tint: String?
	let inactiveTint: String?
	let labels: Bool?
	/// バーの上の欄の場所を OS に用意させるか。中身は Ruvo が描く。
	let accessory: Bool?
}

/// TS の部品が描いた絵柄。`[幅, 高さ, 倍率, RGBA8 の base64]` で届く。
private struct TabPicture: Decodable, Equatable {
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

	/// 見える画素がすべて同じ灰色 (黒と白を含む) かどうか。形だけの絵柄は色を OS に任せる。
	private var isPlain: Bool {
		var gray: Int?

		for start in stride(from: 0, to: pixels.count, by: 4) {
			let alpha = Int(pixels[start + 3])

			// 薄い画素は丸めの誤差が大きいので、色の判定に使わない。
			if alpha < 128 {
				continue
			}

			let red = Int(pixels[start]) * 255 / alpha
			let green = Int(pixels[start + 1]) * 255 / alpha
			let blue = Int(pixels[start + 2]) * 255 / alpha

			if max(red, green, blue) - min(red, green, blue) > 12 {
				return false
			}

			if let first = gray, abs(red - first) > 24 {
				return false
			}

			gray = gray ?? red
		}

		return true
	}

	/// 形だけの絵柄は色を OS に任せ、写真や色のある画像は元の色のまま出す画像にする。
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
			.withRenderingMode(isPlain ? .alwaysTemplate : .alwaysOriginal)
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

/// 指定の SF Symbols を、ただの画像にする。
///
/// シンボルのままタブバーに渡すと、OS が塗りの形 (`.fill`) に置き換えることがあり、
/// 切り替えのたびに塗りと線が変わる。描いた画像なら、指定した名前の形のまま出る。
private func tabSymbol(_ name: String, label: String) -> UIImage? {
	let size = UIImage.SymbolConfiguration(pointSize: 18, weight: .medium, scale: .large)

	guard let symbol = UIImage(systemName: name, withConfiguration: size) else {
		return nil
	}

	let image = UIGraphicsImageRenderer(size: symbol.size)
		.image { _ in symbol.draw(at: .zero) }
		.withRenderingMode(.alwaysTemplate)

	// 見出しを隠しても、読み上げで区別できるようにする。
	image.accessibilityLabel = label

	return image
}

/// 絵柄と見出しを 1 枚の画像にする。
///
/// iOS 26 は選んでいないタブの見出しの色を変えられないので、見出しも画像に描く。
/// 選択の有無で大きさが変わらないように、絵柄の場所の高さは固定する。
private func tabTitled(_ icon: UIImage?, _ label: String, color: UIColor) -> UIImage {
	let style = NSMutableParagraphStyle()

	style.alignment = .center
	style.lineBreakMode = .byTruncatingTail

	let attributes: [NSAttributedString.Key: Any] = [
		.font: UIFont.systemFont(ofSize: 10, weight: .medium),
		.foregroundColor: color,
		.paragraphStyle: style,
	]
	let text = label as NSString
	let textSize = text.size(withAttributes: attributes)
	let iconSize = icon?.size ?? .zero
	let iconHeight = max(iconSize.height, 28)
	let size = CGSize(
		width: max(iconSize.width, min(ceil(textSize.width), 80)),
		height: iconHeight + ceil(textSize.height)
	)

	// 元の色で出す画像は塗り替えない。
	let drawn = icon?.renderingMode == .alwaysOriginal
		? icon
		: icon?.withTintColor(color, renderingMode: .alwaysOriginal)

	return UIGraphicsImageRenderer(size: size).image { _ in
		drawn?.draw(at: CGPoint(
			x: (size.width - iconSize.width) / 2,
			y: (iconHeight - iconSize.height) / 2
		))
		text.draw(
			in: CGRect(x: 0, y: iconHeight, width: size.width, height: ceil(textSize.height)),
			withAttributes: attributes
		)
	}
}

/// ガラスの外と内で使う画像。選択が確定する前に両方とも OS に渡す。
private struct TabImages {
	let normal: UIImage?
	let active: UIImage?
}

/// TabView に見せる状態。
@MainActor private final class TabModel: ObservableObject {
	@Published var items: [TabItem] = []
	@Published private(set) var images: [TabImages] = []
	private var pictures: [TabPicture?] = []
	@Published var selected = ""
	@Published var tint: Color?
	@Published var inactiveTint: UIColor?
	@Published var labels = true
	@Published var accessory = false
	var instance = 0
	/// 欄の位置を、TabView を載せる面の座標にするための面。
	weak var host: TabHostView?
	/// OS が置いた欄の枠 (ウィンドウの座標) と、最後に TS に知らせた値。
	var slot = CGRect.zero
	private var placed: [String: Double] = [:]

	/// OS が置いた欄の枠を TS に知らせる。TS はそこに中身を描く。面の大きさが変わった時にも呼ぶ。
	func place() {
		guard let host = host, host.window != nil, slot.width > 0, slot.height > 0 else {
			return
		}

		let local = host.convert(slot, from: nil)
		let value: [String: Double] = [
			"x": Double(local.minX), "y": Double(local.minY),
			"width": Double(local.width), "height": Double(local.height),
			"hostWidth": Double(host.bounds.width), "hostHeight": Double(host.bounds.height),
		]

		if value == placed {
			return
		}

		placed = value

		let name = "v\(instance)_accessory"

		// SwiftUI の表示の更新中に TS を呼ばないように、次の回で送る。
		DispatchQueue.main.async {
			Bridge.emit("tabBar", name, value)
		}
	}

	/// 押されたタブの値を送る。選び直しも送る。
	func select(_ value: String) {
		defer { host?.refreshBar() }

		if items.contains(where: { $0.value == value && $0.disabled == true }) {
			// 同じ値を入れ直して、TabView の表示を戻す。
			objectWillChange.send()
			return
		}

		selected = value
		Bridge.emit("tabBar", "v\(instance)_select", value)
	}

	/// 見出しを画像に描くか。選んでいないタブの色を指定した時だけ描く。
	var drawsLabels: Bool {
		labels && inactiveTint != nil
	}

	/// 選択だけが変わったときは同じ画像を使い、ガラスの移動中に絵柄を作り直さない。
	func updateImages(_ props: TabProps, pictures: [TabPicture?]) {
		let tint = tabColor(props.tint)
		let inactiveTint = tabColor(props.inactiveTint).map { UIColor($0) }
		let labels = props.labels ?? true

		guard items != props.items || self.pictures != pictures || self.tint != tint
			|| self.inactiveTint != inactiveTint || self.labels != labels
		else {
			return
		}

		items = props.items
		self.pictures = pictures
		self.tint = tint
		self.inactiveTint = inactiveTint
		self.labels = labels
		images = items.enumerated().map { index, item in
			let slot = index * 2
			let normal = item.icon.flatMap { tabSymbol($0, label: item.label) }
				?? picture(slot)
				?? (item.role == "search" ? tabSymbol("magnifyingglass", label: item.label) : nil)
			let active = item.selectedIcon.flatMap { tabSymbol($0, label: item.label) }
				?? picture(slot + 1) ?? normal

			return TabImages(
				normal: styled(normal, item: item, chosen: false),
				active: styled(active, item: item, chosen: true)
			)
		}
	}

	/// 通常と選択中の順に届く絵柄を必要なものだけ画像にする。
	private func picture(_ slot: Int) -> UIImage? {
		pictures.indices.contains(slot) ? pictures[slot]?.image : nil
	}

	/// 選んでいないタブに色の指定があれば、その色で塗る。
	/// iOS 26 は選んでいないタブの色の設定を使わないので、画像に色を付ける。
	private func styled(_ icon: UIImage?, item: TabItem, chosen: Bool) -> UIImage? {
		guard let color = inactiveTint else {
			return icon
		}

		let colored = icon?.renderingMode == .alwaysOriginal

		if !drawsLabels {
			return chosen || colored ? icon : icon?.withTintColor(color, renderingMode: .alwaysOriginal)
		}

		// 選んだタブは `tint` に任せ、ほかは指定の色のまま出す。
		// 元の色の画像は全体を塗れないので、選んだ見出しの色もここで決める。
		let selectedColor: UIColor = colored ? tint.map { UIColor($0) } ?? .tintColor : .black
		let drawn = tabTitled(icon, item.label, color: chosen ? selectedColor : color)
			.withRenderingMode(chosen && !colored ? .alwaysTemplate : .alwaysOriginal)

		drawn.accessibilityLabel = item.label

		return drawn
	}

	/// OS が両方の絵柄を扱える場合は、SwiftUI 側の画像を選択のたびに差し替えない。
	func image(_ index: Int) -> UIImage? {
		guard images.indices.contains(index), items.indices.contains(index) else {
			return nil
		}

		let pair = images[index]
		let chosen = items[index].value == selected

		return chosen && host?.paired != true ? pair.active : pair.normal
	}
}

/// 中身は Ruvo が描くので、TabView の中身は空にする。
private struct TabsView: View {
	@ObservedObject var model: TabModel

	var body: some View {
		tabs
			.modifier(AccessoryPlace(model: model))
			.tint(model.tint)
			// 見出しの有無は、作り直さないと項目に反映されない。
			.id("\(model.labels) \(model.drawsLabels)")
	}

	private var selection: Binding<String> {
		Binding(get: { model.selected }, set: { model.select($0) })
	}

	/// 検索のタブがあれば、iOS 18 以降は役割を付けた Tab にする。OS が検索タブを分けて置く。
	@ViewBuilder private var tabs: some View {
		if #available(iOS 18.0, *), model.items.contains(where: { $0.role == "search" }) {
			TabView(selection: selection) {
				ForEach(Array(model.items.enumerated()), id: \.element.value) { index, item in
					Tab(value: item.value, role: item.role == "search" ? .search : nil) {
						content
					} label: {
						label(index, item)
					}
					.badge(item.badge.map { Text($0) })
				}
			}
		} else {
			TabView(selection: selection) {
				ForEach(Array(model.items.enumerated()), id: \.element.value) { index, item in
					content
						.tabItem { label(index, item) }
						.badge(item.badge.map { Text($0) })
						.tag(item.value)
				}
			}
		}
	}

	private var content: some View {
		Color.clear.background(ClearBehind())
	}

	@ViewBuilder private func label(_ index: Int, _ item: TabItem) -> some View {
		if let image = model.image(index) {
			Image(uiImage: image)
		}

		if model.labels && !model.drawsLabels {
			Text(item.label)
		}
	}
}

/// SwiftUI の `tabViewBottomAccessory` で欄の場所とガラスを OS に任せ、中身は空にする。
/// iOS 26 より前は欄がないので、TS が自分で置く。
private struct AccessoryPlace: ViewModifier {
	@ObservedObject var model: TabModel

	@ViewBuilder func body(content: Content) -> some View {
		#if compiler(>=6.2)
		if #available(iOS 26.0, *), model.accessory {
			content.tabViewBottomAccessory {
				Color.clear
					.frame(maxWidth: .infinity, maxHeight: .infinity)
					.onGeometryChange(for: CGRect.self) { proxy in
						proxy.frame(in: .global)
					} action: { rect in
						model.slot = rect
						model.place()
					}
			}
		} else {
			content
		}
		#else
		content
		#endif
	}
}

/// タブの中身の下にある面を透かす。
///
/// TabView はタブの面を、そのタブを初めて選んだ時に不透明な地色で作る。作られた面の
/// 側から親をたどって透かさないと、ガラスのタブバーの後ろに白い帯が残る。
private struct ClearBehind: UIViewRepresentable {
	func makeUIView(context: Context) -> ClearingView {
		ClearingView()
	}

	func updateUIView(_ view: ClearingView, context: Context) {
		view.setNeedsLayout()
	}
}

private final class ClearingView: UIView {
	override func didMoveToWindow() {
		super.didMoveToWindow()
		clearAncestors()

		// 親の地色は、画面に載った後に入ることがある。
		DispatchQueue.main.async { [weak self] in
			self?.clearAncestors()
		}
	}

	override func layoutSubviews() {
		super.layoutSubviews()
		clearAncestors()
	}

	/// TabView を載せる面までの、すべての親を透かす。
	private func clearAncestors() {
		var next = superview

		while let view = next, !(view is TabHostView) {
			view.backgroundColor = .clear
			next = view.superview
		}
	}
}

/// TabView を載せる面。タブバー以外の背景を透かし、後ろの Ruvo の画面を見せる。
private final class TabHostView: UIView {
	private let host: UIHostingController<TabsView>
	private let model: TabModel
	private var refreshPending = false
	private weak var pairedBar: UITabBar?

	/// 項目の増減やバーの再作成によって以前の対応が失われたら、SwiftUI の選択表示に戻す。
	var paired: Bool {
		pairedBar?.items?.count == model.images.count
	}

	init(model: TabModel) {
		self.model = model
		host = UIHostingController(rootView: TabsView(model: model))
		super.init(frame: .zero)
		backgroundColor = .clear
		host.view.backgroundColor = .clear
		host.view.frame = bounds
		host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
		addSubview(host.view)
		model.host = self
	}

	/// 欄があるときは面が広いので、タブバー以外に触れた指は後ろの Ruvo の画面に渡す。
	override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
		if model.accessory, let bar = tabBar(in: host.view), !bar.bounds.contains(bar.convert(point, from: self)) {
			return nil
		}

		return super.hitTest(point, with: event)
	}

	private func tabBar(in view: UIView) -> UITabBar? {
		if let bar = view as? UITabBar {
			return bar
		}

		return view.subviews.lazy.compactMap { self.tabBar(in: $0) }.first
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

		if window != nil, host.view.superview === self, host.parent == nil,
			let parent = next as? UIViewController
		{
			parent.addChild(host)
			host.didMove(toParent: parent)
		}

		setNeedsLayout()
	}

	/// ウィンドウを一時的に離れただけでは取り外さず、部品の破棄時に呼ぶ。
	func detach() {
		guard host.parent != nil else {
			return
		}

		host.willMove(toParent: nil)
		host.view.removeFromSuperview()
		host.removeFromParent()
	}

	override func layoutSubviews() {
		super.layoutSubviews()
		clear(host.view)
		model.place()
		refreshBar()
	}

	/// SwiftUI が項目を作り直した後にも画像を設定する。同じ回の更新はまとめる。
	func refreshBar() {
		guard !refreshPending else {
			return
		}

		refreshPending = true
		DispatchQueue.main.async { [weak self] in
			guard let self = self else {
				return
			}

			self.refreshPending = false
			self.clear(self.host.view)
		}
	}

	/// 選択を変えずに、ガラスが通る各項目の内側を OS が描けるようにする。
	/// 「その他」にまとめられた場合は誤った項目に割り当てず、SwiftUI の表示に任せる。
	private func pairImages(_ bar: UITabBar) {
		guard #available(iOS 26.0, *), let buttons = bar.items,
			buttons.count == model.images.count
		else {
			pairedBar = nil
			return
		}

		pairedBar = bar

		for (index, button) in buttons.enumerated() {
			let source = sourceIndex(for: button, at: index)
			let pair = model.images[source]
			let item = model.items[source]
			let disabled = item.disabled == true && item.value != model.selected
			let active = disabled || pair.active === pair.normal ? nil : pair.active

			if button.image !== pair.normal {
				button.image = pair.normal
			}

			if button.selectedImage !== active {
				button.selectedImage = active
			}
		}
	}

	/// 検索タブは OS が別の位置に置くことがある。画像か一意の見出しで照合する。
	private func sourceIndex(for button: UITabBarItem, at index: Int) -> Int {
		if let image = button.image,
			let match = model.images.firstIndex(where: { $0.normal === image || $0.active === image })
		{
			return match
		}

		if let title = button.title, !title.isEmpty, model.items[index].label != title {
			let matches = model.items.indices.filter { model.items[$0].label == title }

			if matches.count == 1 {
				return matches[0]
			}
		}

		return index
	}

	/// タブバーを見つけたら、その内部の背景は OS に任せる。
	private func clear(_ view: UIView) {
		if let bar = view as? UITabBar {
			pairImages(bar)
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

	/// 親が保持する子コントローラーを外し、選択内容とアイコンも手放す。
	func dispose() {
		view?.detach()
		view = nil
		model = nil
	}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(TabMessage.self, from: data) else {
			return view
		}

		let props = message.props

		let model = self.model ?? TabModel()

		self.model = model
		model.instance = message.instance
		model.updateImages(props, pictures: message.icons ?? [])
		model.selected = props.selected ?? ""
		model.accessory = props.accessory ?? false

		if view == nil {
			view = TabHostView(model: model)
		}

		view?.refreshBar()
		return view
	}
}
