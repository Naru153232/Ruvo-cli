// OS の標準の帯。上は UINavigationBar、下は UIToolbar。Toolbar が使う。
// iOS 26 以降の SDK で作ると、OS が Liquid Glass の見た目にする。
import UIKit

/// メニューの行一つ。
private struct BarRow: Decodable, Equatable {
	let label: String
	let disabled: Bool?
	let destructive: Bool?
	let checked: Bool?
}

/// ボタンが開くメニュー。
private struct BarMenu: Decodable, Equatable {
	let title: String?
	let items: [BarRow]
}

/// TS から届くボタン一つ。
private struct BarEntry: Decodable, Equatable {
	let id: String
	let group: Int
	let title: String
	let icon: String?
	let disabled: Bool?
	let destructive: Bool?
	let prominent: Bool?
	let tint: String?
	let menu: BarMenu?
}

/// TS から届く部品の値。下の帯は `leading` にすべてのボタンが入る。
private struct BarProps: Decodable, Equatable {
	let bar: String
	let title: String?
	let leading: [BarEntry]
	let trailing: [BarEntry]
}

private struct BarMessage: Decodable {
	let instance: Int
	let props: BarProps
}

/// `#rrggbb` を色にする。ほかの形は nil。
private func barColor(_ text: String?) -> UIColor? {
	guard let text = text, text.count == 7, text.hasPrefix("#"),
		let value = UInt32(text.dropFirst(), radix: 16)
	else {
		return nil
	}

	return UIColor(
		red: CGFloat((value >> 16) & 0xff) / 255,
		green: CGFloat((value >> 8) & 0xff) / 255,
		blue: CGFloat(value & 0xff) / 255,
		alpha: 1
	)
}

/// 帯を一つ載せる面。帯は自分の高さで、面の縦の中央に置く。
private final class BarHostView: UIView {
	private let bar: UIView

	init(bar: UIView) {
		self.bar = bar
		super.init(frame: .zero)
		backgroundColor = .clear
		addSubview(bar)
	}

	@available(*, unavailable)
	required init?(coder: NSCoder) {
		fatalError("init(coder:) is not supported")
	}

	override func layoutSubviews() {
		super.layoutSubviews()

		let height = bar.sizeThatFits(bounds.size).height

		bar.frame = CGRect(x: 0, y: (bounds.height - height) / 2, width: bounds.width, height: height)
	}
}

/// 帯一つと、押したボタンを TS に知らせる受け口。
@MainActor final class RuvoToolbarBox: ViewBox {
	private var view: BarHostView?
	private var navigation: UINavigationBar?
	private var toolbar: UIToolbar?
	private var shown: BarProps?
	private var instance = 0

	nonisolated init() {}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(BarMessage.self, from: data) else {
			return view
		}

		let props = message.props

		// 同じ値で作り直すと、開いているメニューが閉じる。
		if view != nil && instance == message.instance && shown == props {
			return view
		}

		instance = message.instance
		shown = props

		if view == nil {
			if props.bar == "top" {
				let bar = UINavigationBar()

				navigation = bar
				view = BarHostView(bar: bar)
			} else {
				let bar = UIToolbar()

				toolbar = bar
				view = BarHostView(bar: bar)
			}
		}

		if let navigation = navigation {
			let item = UINavigationItem(title: props.title ?? "")

			item.leftBarButtonItems = buttons(props.leading, flexible: false)
			// 右の並びは、右端から順に渡す。
			item.rightBarButtonItems = buttons(props.trailing, flexible: false).reversed()
			navigation.setItems([item], animated: false)
		}

		toolbar?.setItems(
			[UIBarButtonItem.flexibleSpace()]
				+ buttons(props.leading, flexible: true)
				+ [UIBarButtonItem.flexibleSpace()],
			animated: false
		)
		view?.setNeedsLayout()

		return view
	}

	/// ボタンを並べ、まとまりの間に余白を入れる。iOS 26 は余白でガラスの枠が分かれる。
	private func buttons(_ entries: [BarEntry], flexible: Bool) -> [UIBarButtonItem] {
		var items: [UIBarButtonItem] = []
		var group: Int?

		for entry in entries {
			if let last = group, last != entry.group {
				if flexible {
					items.append(UIBarButtonItem.flexibleSpace())
				} else {
					let space = UIBarButtonItem(barButtonSystemItem: .fixedSpace, target: nil, action: nil)

					space.width = 8
					items.append(space)
				}
			}

			group = entry.group
			items.append(button(entry))
		}

		return items
	}

	/// ボタン一つ。メニューがあれば、押すとすぐに開く。
	private func button(_ entry: BarEntry) -> UIBarButtonItem {
		let image = entry.icon.flatMap { UIImage(systemName: $0) }
		// 絵柄があるときは、名前を読み上げにだけ使う。
		let title = image == nil ? entry.title : ""
		let name = "v\(instance)_press"
		let id = entry.id
		let item: UIBarButtonItem

		if let menu = entry.menu {
			let rows = menu.items.enumerated().map { index, row -> UIAction in
				var attributes: UIMenuElement.Attributes = []

				if row.disabled == true {
					attributes.insert(.disabled)
				}

				if row.destructive == true {
					attributes.insert(.destructive)
				}

				return UIAction(
					title: row.label, attributes: attributes, state: row.checked == true ? .on : .off
				) { _ in
					Bridge.emit("toolbar", name, ["id": id, "menu": index, "label": row.label] as [String: Any])
				}
			}

			item = UIBarButtonItem(
				title: image == nil ? title : nil, image: image, primaryAction: nil,
				menu: UIMenu(title: menu.title ?? "", children: rows)
			)
		} else {
			item = UIBarButtonItem(primaryAction: UIAction(title: title, image: image) { _ in
				Bridge.emit("toolbar", name, ["id": id])
			})
		}

		item.accessibilityLabel = entry.title
		item.isEnabled = entry.disabled != true
		item.tintColor = entry.destructive == true ? .systemRed : barColor(entry.tint)

		if entry.prominent == true {
			#if compiler(>=6.2)
			if #available(iOS 26.0, *) {
				item.style = .prominent
			} else {
				item.style = .done
			}
			#else
			item.style = .done
			#endif
		}

		return item
	}
}
