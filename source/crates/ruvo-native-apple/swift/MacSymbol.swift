// SF Symbols の絵柄を、macOS の画面に重ねる部品にする。ruvo の SymbolView が使う。
import AppKit

/// TS から届く部品の値。
private struct SymbolProps: Decodable {
	let name: String
	let size: Double?
	let color: String?
	/// CSS の文字の色。Engine が足す。
	let inherited: String?
	let weight: String?
}

private struct SymbolMessage: Decodable {
	let props: SymbolProps
}

/// `#rrggbb` を色にする。ほかの形は文字の色にする。
private func symbolColor(_ text: String?) -> NSColor {
	guard let text = text, text.count == 7, text.hasPrefix("#"),
		let value = UInt32(text.dropFirst(), radix: 16)
	else {
		return .labelColor
	}

	return NSColor(
		srgbRed: CGFloat((value >> 16) & 0xff) / 255,
		green: CGFloat((value >> 8) & 0xff) / 255,
		blue: CGFloat(value & 0xff) / 255,
		alpha: 1
	)
}

private func symbolWeight(_ text: String?) -> NSFont.Weight {
	switch text {
	case "light": return .light
	case "medium": return .medium
	case "semibold": return .semibold
	case "bold": return .bold
	default: return .regular
	}
}

/// 操作を受けず、下のボタンに通す絵柄。
private final class RuvoSymbolImageView: NSImageView {
	override func hitTest(_ point: NSPoint) -> NSView? {
		return nil
	}
}

/// 絵柄一つ。
@MainActor final class RuvoSymbolBox: ViewBox {
	private var image: RuvoSymbolImageView?

	nonisolated init() {}

	func update(_ data: Data) -> AnyObject? {
		guard let props = try? JSONDecoder().decode(SymbolMessage.self, from: data).props else {
			return image
		}

		let view = image ?? RuvoSymbolImageView()
		let configuration = NSImage.SymbolConfiguration(
			pointSize: CGFloat(props.size ?? 24), weight: symbolWeight(props.weight)
		)

		image = view
		view.imageScaling = .scaleProportionallyUpOrDown
		view.image = NSImage(systemSymbolName: props.name, accessibilityDescription: nil)?
			.withSymbolConfiguration(configuration)
		view.contentTintColor = symbolColor(props.color ?? props.inherited)
		// 読み上げる名前は、描画面の側が持つ。
		view.setAccessibilityElement(false)
		return view
	}
}
