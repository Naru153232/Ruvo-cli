// 表示データの row と column を並べる。SwiftUI の HStack と VStack では、子ごとの揃え方と
// 残りの分け合い方を CSS と同じにできないため、計算を持つ。
import SwiftUI

/// 親から渡された長さいっぱいに広がる向き。
struct Fill {
	var width: Bool
	var height: Bool
}

/// 並べる側が使う、子の指定。
struct FlexItem: LayoutValueKey {
	static let defaultValue = FlexItem(grow: false, cross: "stretch")

	var grow: Bool
	var cross: String
}

/// 1 方向に折り返さずに並べる。
struct FlexLayout: Layout {
	let row: Bool
	let justify: String
	let gap: CGFloat
	let fill: Fill

	/// 並べた結果。大きさは余白を含まない。
	private struct Arrangement {
		var size: CGSize
		var items: [CGSize]
	}

	/// 自分の大きさを返す。
	func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
		arrange(proposal, fill, subviews).size
	}

	/// 決まった枠の中に子を置く。
	func placeSubviews(
		in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
	) {
		let whole = Fill(width: true, height: true)
		let items = arrange(ProposedViewSize(bounds.size), whole, subviews).items
		let used = items.reduce(0) { $0 + main($1) } + gaps(subviews)
		let free = max(0, main(bounds.size) - used)
		var position = justify == "center" ? free / 2 : justify == "end" ? free : 0
		var space = gap

		if justify == "between" && items.count > 1 {
			space += free / CGFloat(items.count - 1)
		}

		for (view, size) in zip(subviews, items) {
			let rest = cross(bounds.size) - cross(size)
			let name = view[FlexItem.self].cross
			let side = name == "center" ? rest / 2 : name == "end" ? rest : 0
			let origin = row
				? CGPoint(x: bounds.minX + position, y: bounds.minY + side)
				: CGPoint(x: bounds.minX + side, y: bounds.minY + position)

			view.place(at: origin, anchor: .topLeading, proposal: ProposedViewSize(size))
			position += main(size) + space
		}
	}

	/// 向きに合わせて子の大きさを決める。
	private func arrange(
		_ proposal: ProposedViewSize, _ fill: Fill, _ subviews: Subviews
	) -> Arrangement {
		let width = finite(proposal.width)
		let height = finite(proposal.height)

		return row
			? arrangeRow(width, height, fill, subviews)
			: arrangeColumn(width, height, fill, subviews)
	}

	/// 幅を配ってから、その幅での高さを求める。
	private func arrangeRow(
		_ width: CGFloat?, _ height: CGFloat?, _ fill: Fill, _ subviews: Subviews
	) -> Arrangement {
		var widths = subviews.map { $0.sizeThatFits(.unspecified).width }
		let natural = widths.reduce(0, +) + gaps(subviews)
		let total = width.map { fill.width ? $0 : min($0, natural) } ?? natural

		distribute(&widths, total - natural, subviews)

		if natural > total {
			let sum = widths.reduce(0, +)
			let scale = sum > 0 ? max(0, total - gaps(subviews)) / sum : 0

			widths = widths.map { $0 * scale }
		}

		let heights = zip(subviews, widths).map { view, width in
			view.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
		}
		let tallest = heights.max() ?? 0
		let side = height.map { fill.height ? $0 : min($0, tallest) } ?? tallest
		let items = zip(subviews, zip(widths, heights)).map { view, size in
			// 高さの決まった子は、渡した長さではなく自分の高さを返す。
			let stretched = view[FlexItem.self].cross == "stretch"
			let fitted = stretched
				? view.sizeThatFits(ProposedViewSize(width: size.0, height: side)).height
				: min(size.1, side)

			return CGSize(width: size.0, height: fitted)
		}

		return Arrangement(size: CGSize(width: total, height: side), items: items)
	}

	/// 幅を決めてから、高さの残りを配る。
	private func arrangeColumn(
		_ width: CGFloat?, _ height: CGFloat?, _ fill: Fill, _ subviews: Subviews
	) -> Arrangement {
		let ideals = subviews.map { $0.sizeThatFits(.unspecified).width }
		let widest = ideals.max() ?? 0
		let side = width.map { fill.width ? $0 : min($0, widest) } ?? widest
		let sizes = zip(subviews, ideals).map { view, ideal in
			let stretched = view[FlexItem.self].cross == "stretch"
			let width = stretched ? side : min(ideal, side)
			let size = view.sizeThatFits(ProposedViewSize(width: width, height: nil))

			// 幅の決まった子は、渡した長さではなく自分の幅を返す。
			return CGSize(width: stretched ? size.width : width, height: size.height)
		}
		var heights = sizes.map(\.height)
		let natural = heights.reduce(0, +) + gaps(subviews)
		let total = height.map { fill.height ? $0 : min($0, natural) } ?? natural

		distribute(&heights, total - natural, subviews)

		let items = zip(sizes, heights).map { CGSize(width: $0.width, height: $1) }

		return Arrangement(size: CGSize(width: side, height: total), items: items)
	}

	/// 残りを、伸びる子で等分する。
	private func distribute(_ lengths: inout [CGFloat], _ free: CGFloat, _ subviews: Subviews) {
		let growing = subviews.indices.filter { subviews[$0][FlexItem.self].grow }

		guard free > 0, !growing.isEmpty else {
			return
		}

		for index in growing {
			lengths[index] += free / CGFloat(growing.count)
		}
	}

	/// 子の間に空ける長さの合計を返す。
	private func gaps(_ subviews: Subviews) -> CGFloat {
		gap * CGFloat(max(0, subviews.count - 1))
	}

	/// 並べる向きの長さを返す。
	private func main(_ size: CGSize) -> CGFloat {
		row ? size.width : size.height
	}

	/// 並べる向きと交差する長さを返す。
	private func cross(_ size: CGSize) -> CGFloat {
		row ? size.height : size.width
	}

	/// 決まっていない長さと、上限のない長さを同じに扱う。
	private func finite(_ length: CGFloat?) -> CGFloat? {
		length.flatMap { $0.isFinite ? $0 : nil }
	}
}
