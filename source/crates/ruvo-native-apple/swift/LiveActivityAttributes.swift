// アプリと拡張機能で共有する、ライブアクティビティの型。両方で同じ名前と形にする。
#if canImport(ActivityKit) && os(iOS)
import ActivityKit
import Foundation

@available(iOS 16.1, *)
public struct RuvoActivityAttributes: ActivityAttributes {
	/// 表示を変えるたびに送る内容。OS の上限は 4 KB。
	public struct ContentState: Codable, Hashable {
		public var title: String
		public var subtitle: String?
		/// 右側や Dynamic Island に出す短い値。
		public var value: String?
		/// 0 から 1 の進み具合。
		public var progress: Double?
		/// この時刻までの残り時間を OS が数える。
		public var endsAt: Date?
		/// SF Symbols の名前。
		public var symbol: String?
		/// #rrggbb の色。
		public var tint: String?
		/// ロック画面と Dynamic Island のボタン。4 個まで。押せるのは iOS 17 以降。
		public var actions: [Action]?
		/// staleDate を過ぎたら、見出しと説明の代わりに出す文字。
		public var staleTitle: String?
		public var staleSubtitle: String?
	}

	/// ボタン 1 つ。
	public struct Action: Codable, Hashable {
		public var id: String
		public var label: String
		public var symbol: String?
		public var tint: String?
		public var selected: Bool?
	}

	/// アプリが付ける種類の名前。開始後は変えられない。
	public var name: String
}
#endif
