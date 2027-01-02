// 保存された表示データを SwiftUI で描き、WidgetKit に渡す。
// ウィジェットの一覧を持つ入口は、CLI が設定ファイルから作る。
import SwiftUI
import WidgetKit
#if RUVO_ACTIONS && os(iOS)
import AppIntents
#endif

/// ある時点の中身。
struct Entry: TimelineEntry {
	let date: Date
	/// ボタンの出来事に付ける、データの名前。
	let name: String
	let root: Element
}

/// 保存された中身と、その日時ごとの予定を渡す。次の読み直しは、アプリが頼んだときだけ行う。
struct Provider: TimelineProvider {
	let variants: [(WidgetFamily, String)]
	let application: String

	/// 読み込みの間に見せる形を返す。
	func placeholder(in context: Context) -> Entry {
		entries(context.family)[0]
	}

	/// 追加する画面の見本を返す。
	func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
		completion(entries(context.family)[0])
	}

	/// 予定の日時に OS が中身を切り替える。最後のものは、次の依頼まで表示し続ける。
	func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
		completion(Timeline(entries: entries(context.family), policy: .never))
	}

	/// 実際の表示サイズに対応するデータだけを読む。
	private func entries(_ family: WidgetFamily) -> [Entry] {
		let name = variants.first { $0.0 == family }?.1 ?? variants.first?.1 ?? ""
		let now = Date()
		let steps = Element.load(name, now: now) ?? [(now, Element.placeholder(application))]

		return steps.map { Entry(date: $0.0, name: name, root: $0.1) }
	}
}

/// 同じ種類のサイズをまとめたウィジェットを作る。
func makeWidget(
	_ kind: String, title: String, variants: [(WidgetFamily, String)], application: String
) -> some WidgetConfiguration {
	StaticConfiguration(
		kind: kind, provider: Provider(variants: variants, application: application)
	) { entry in
		RootView(root: entry.root, name: entry.name)
	}
	.configurationDisplayName(title)
	.supportedFamilies(variants.map { $0.0 })
	.contentMarginsDisabled()
}

/// 一番外側の要素。背景は、OS が外したり変えたりできる形で渡す。
struct RootView: View {
	let root: Element
	let name: String

	@Environment(\.colorScheme) private var scheme

	var body: some View {
		let back = color(root.background, scheme)
		let content = ElementView(element: root, parentRow: nil, name: name)
			.frame(maxWidth: .infinity, maxHeight: .infinity)
			// 小さいウィジェットは Link が効かないので、一番外側の href は全体の行き先にする。
			.widgetURL(root.href.flatMap { URL(string: $0) })

		if #available(iOS 17.0, macOS 14.0, *) {
			content.containerBackground(back, for: .widget)
		} else {
			content.background(back)
		}
	}
}

/// 要素 1 つと、その子孫。
struct ElementView: View {
	let element: Element
	/// 親が横に並べるか。一番外側では nil。
	let parentRow: Bool?
	let name: String

	@Environment(\.colorScheme) private var scheme
	/// 文字サイズの設定。1 では丸めの影響が大きいので、100 に掛けた値を使う。
	@ScaledMetric(relativeTo: .body) var percent: CGFloat = 100

	/// 要素の指定だけを受け取る。
	init(element: Element, parentRow: Bool?, name: String) {
		self.element = element
		self.parentRow = parentRow
		self.name = name
	}

	var body: some View {
		let isRoot = parentRow == nil
		let box = content
			.padding(insets)
			.background(isRoot ? Color.clear : color(element.background, scheme))
			.clipShape(RoundedRectangle(cornerRadius: isRoot ? 0 : element.radius ?? 0))
			.frame(width: width, height: height)

		pressable(labelled(box))
	}

	/// 読み上げる名前があれば、子をまとめて一つにする。
	@ViewBuilder private func labelled(_ box: some View) -> some View {
		if let label = element.label {
			box.accessibilityElement(children: .ignore).accessibilityLabel(Text(verbatim: label))
		} else {
			box
		}
	}

	/// action があればボタン (iOS 17 以降)、href があればリンクにする。
	@ViewBuilder private func pressable(_ view: some View) -> some View {
		#if RUVO_ACTIONS && os(iOS)
		if #available(iOS 17.0, *), let action = element.action {
			Button(intent: RuvoWidgetActionIntent(widget: name, actionId: action)) {
				view
			}
			.buttonStyle(.plain)
		} else {
			linked(view)
		}
		#else
		linked(view)
		#endif
	}

	/// 一番外側の href は RootView の widgetURL が受け持つ。
	@ViewBuilder private func linked(_ view: some View) -> some View {
		if parentRow != nil, let url = element.href.flatMap({ URL(string: $0) }) {
			Link(destination: url) {
				view
			}
		} else {
			view
		}
	}

	/// 余白の内側。
	@ViewBuilder private var content: some View {
		if element.type == "text" {
			Text(verbatim: element.text ?? "")
				.font(.system(
					size: (element.size ?? 16) * percent / 100,
					weight: element.bold == true ? .bold : .regular
				))
				.foregroundColor(color(element.color, scheme))
				.multilineTextAlignment(alignment)
				.lineLimit(element.lines)
				.frame(
					maxWidth: fill.width ? .infinity : nil,
					maxHeight: fill.height ? .infinity : nil,
					alignment: frameAlignment
				)
		} else {
			container
		}
	}

	/// 子を並べる枠。
	private var container: some View {
		let children = element.children ?? []
		let row = element.type == "row"

		return FlexLayout(
			row: row, justify: element.justify ?? "start", gap: element.gap ?? 0, fill: fill
		) {
			ForEach(children.indices, id: \.self) { index in
				let child = children[index]

				ElementView(element: child, parentRow: row, name: name)
					.layoutValue(
						key: FlexItem.self,
						value: FlexItem(grow: child.grow ?? false, cross: child.cross ?? "stretch")
					)
			}
		}
	}

	/// 渡された長さいっぱいに広がる向きを返す。長さの指定がある向きは、外側の枠が長さを決める。
	private var fill: Fill {
		let grow = element.grow ?? false
		let stretch = (element.cross ?? "stretch") == "stretch"

		guard let parentRow else {
			return Fill(width: true, height: true)
		}

		return Fill(
			width: width != nil || (parentRow ? grow : stretch),
			height: height != nil || (parentRow ? stretch : grow)
		)
	}

	/// 固定する幅。伸びる向きでは、親が決めた長さに従う。
	private var width: CGFloat? {
		guard let parentRow, !(parentRow && element.grow == true) else {
			return nil
		}

		return element.width
	}

	/// 固定する高さ。伸びる向きでは、親が決めた長さに従う。
	private var height: CGFloat? {
		guard let parentRow, parentRow || element.grow != true else {
			return nil
		}

		return element.height
	}

	/// 上、右、下、左の余白を SwiftUI の順に直す。
	private var insets: EdgeInsets {
		guard let sides = element.padding, sides.count == 4 else {
			return EdgeInsets()
		}

		return EdgeInsets(top: sides[0], leading: sides[3], bottom: sides[2], trailing: sides[1])
	}

	/// 行ごとの揃え方。
	private var alignment: TextAlignment {
		switch element.align {
		case "center":
			return .center
		case "end":
			return .trailing
		default:
			return .leading
		}
	}

	/// 段落全体の、枠の中での位置。
	private var frameAlignment: Alignment {
		switch element.align {
		case "center":
			return .top
		case "end":
			return .topTrailing
		default:
			return .topLeading
		}
	}
}

/// 今の配色に合う #AARRGGBB の色を返す。指定がなければ透明にする。
private func color(_ values: [String]?, _ scheme: ColorScheme) -> Color {
	guard let values, values.count == 2,
		let value = UInt32((scheme == .dark ? values[1] : values[0]).dropFirst(), radix: 16)
	else {
		return .clear
	}

	/// 指定した桁の 8 ビットを 0 から 1 にする。
	func part(_ shift: UInt32) -> Double {
		Double((value >> shift) & 0xFF) / 255
	}

	return Color(.sRGB, red: part(16), green: part(8), blue: part(0), opacity: part(24))
}
