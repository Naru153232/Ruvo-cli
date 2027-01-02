// アプリの Engine が計算した表示データ。形式は docs/decisions/widgets.md にある。
import Foundation

/// 並べる枠、または文字。
struct Element: Decodable {
	var type: String
	var children: [Element]?
	var justify: String?
	var gap: CGFloat?
	var cross: String?
	var grow: Bool?
	var width: CGFloat?
	var height: CGFloat?
	/// 上、右、下、左。
	var padding: [CGFloat]?
	/// 明るい配色と暗い配色。
	var background: [String]?
	var radius: CGFloat?
	var label: String?
	var text: String?
	var size: CGFloat?
	var bold: Bool?
	var align: String?
	var color: [String]?
	var lines: Int?
	/// 押すと開く URL。
	var href: String?
	/// 押すと JS に届けるボタンの名前。
	var action: String?
}

/// 保存されるファイルの中身。
private struct Content: Decodable {
	var version: Int
	var root: Element
	/// 日時ごとの中身。日時の順。
	var timeline: [Step]?
}

/// その日時 (1970 年からのミリ秒) から出す中身。
private struct Step: Decodable {
	var date: Double
	var root: Element
}

extension Element {
	/// アプリが最後に保存した中身を、出し始める日時の順に読む。まだないか、読めない版なら nil。
	/// 先頭は今出すもので、過ぎた分は省く。
	static func load(_ name: String, now: Date) -> [(Date, Element)]? {
		guard let file = folder()?.appendingPathComponent(name + ".json"),
			let data = try? Data(contentsOf: file),
			let content = try? JSONDecoder().decode(Content.self, from: data),
			content.version == 1
		else {
			return nil
		}

		guard let steps = content.timeline, !steps.isEmpty else {
			return [(now, content.root)]
		}

		let dated = steps.map { (Date(timeIntervalSince1970: $0.date / 1000), $0.root) }
		let current = dated.last { $0.0 <= now } ?? dated[0]

		return [(now, current.1)] + dated.filter { $0.0 > now }
	}

	/// アプリがまだ一度も中身を送っていないときに、アプリの名前を表示する。
	static func placeholder(_ title: String) -> Element {
		let text = Element(
			type: "text", cross: "center", text: title, size: 16, align: "center",
			color: ["#FF111827", "#FFF9FAFB"]
		)

		return Element(
			type: "column", children: [text], justify: "center", padding: [16, 16, 16, 16],
			background: ["#FFFFFFFF", "#FF1F2937"]
		)
	}

	/// 本体と同じ決まりで、このアプリの保存先を求める。
	private static func folder() -> URL? {
		guard let id = Bundle.main.object(forInfoDictionaryKey: "RuvoHostBundleIdentifier") as? String,
			!id.isEmpty, let home = home()
		else {
			return nil
		}

		return URL(fileURLWithPath: home, isDirectory: true)
			.appendingPathComponent("Library/Application Support/dev.ruvo.widgets", isDirectory: true)
			.appendingPathComponent(id, isDirectory: true)
	}

	/// サンドボックスの中のホームではなく、アプリの本体と共有する起点を返す。
	private static func home() -> String? {
		#if os(iOS)
		// 実機向けの配布版は App Group、シミュレーターは端末ごとの共有フォルダーを使う。
		if let group = Bundle.main.object(forInfoDictionaryKey: "RuvoAppGroup") as? String {
			return FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?.path
		}

		return ProcessInfo.processInfo.environment["SIMULATOR_SHARED_RESOURCES_DIRECTORY"]
		#else
		guard let user = getpwuid(getuid()) else {
			return nil
		}

		return String(cString: user.pointee.pw_dir)
		#endif
	}
}
