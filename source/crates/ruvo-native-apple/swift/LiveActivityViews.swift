// ライブアクティビティの表示。widgets の拡張機能に入れる。
import ActivityKit
import SwiftUI
import WidgetKit

/// #rrggbb を色にする。読めなければ OS の強調色。
private func ruvoTint(_ text: String?) -> Color {
	guard let text = text, text.count == 7, text.hasPrefix("#"), let value = UInt32(text.dropFirst(), radix: 16) else {
		return .accentColor
	}

	return Color(
		red: Double((value >> 16) & 0xff) / 255,
		green: Double((value >> 8) & 0xff) / 255,
		blue: Double(value & 0xff) / 255)
}

/// 右側に出す値。残り時間があればそれを優先する。
@available(iOS 16.2, *)
private struct Trailing: View {
	let state: RuvoActivityAttributes.ContentState

	var body: some View {
		if let end = state.endsAt {
			Text(timerInterval: Date()...max(end, Date()), countsDown: true)
				.monospacedDigit()
				.multilineTextAlignment(.trailing)
		} else if let value = state.value {
			Text(value).bold()
		}
	}
}

/// ロック画面と通知の一覧に出す表示。
@available(iOS 16.2, *)
private struct LockView: View {
	let state: RuvoActivityAttributes.ContentState

	var body: some View {
		VStack(alignment: .leading, spacing: 8) {
			HStack(spacing: 10) {
				if let symbol = state.symbol {
					Image(systemName: symbol).foregroundColor(ruvoTint(state.tint))
				}

				VStack(alignment: .leading, spacing: 2) {
					Text(state.title).font(.headline).lineLimit(1)

					if let subtitle = state.subtitle {
						Text(subtitle).font(.subheadline).foregroundColor(.secondary).lineLimit(2)
					}
				}

				Spacer()
				Trailing(state: state).font(.title3)
			}

			if let progress = state.progress {
				ProgressView(value: progress).tint(ruvoTint(state.tint))
			}
		}
		.padding(16)
	}
}

@available(iOS 16.2, *)
struct RuvoLiveActivity: Widget {
	var body: some WidgetConfiguration {
		ActivityConfiguration(for: RuvoActivityAttributes.self) { context in
			LockView(state: context.state)
		} dynamicIsland: { context in
			let state = context.state

			return DynamicIsland {
				DynamicIslandExpandedRegion(.leading) {
					if let symbol = state.symbol {
						Image(systemName: symbol).foregroundColor(ruvoTint(state.tint)).font(.title2)
					}
				}
				DynamicIslandExpandedRegion(.trailing) {
					Trailing(state: state).font(.title3)
				}
				DynamicIslandExpandedRegion(.center) {
					Text(state.title).font(.headline).lineLimit(1)
				}
				DynamicIslandExpandedRegion(.bottom) {
					VStack(spacing: 6) {
						if let subtitle = state.subtitle {
							Text(subtitle).font(.subheadline).foregroundColor(.secondary).lineLimit(2)
						}

						if let progress = state.progress {
							ProgressView(value: progress).tint(ruvoTint(state.tint))
						}
					}
				}
			} compactLeading: {
				if let symbol = state.symbol {
					Image(systemName: symbol).foregroundColor(ruvoTint(state.tint))
				} else {
					Text(state.title.prefix(1))
				}
			} compactTrailing: {
				Trailing(state: state).frame(maxWidth: 56)
			} minimal: {
				Image(systemName: state.symbol ?? "circle.fill").foregroundColor(ruvoTint(state.tint))
			}
			.keylineTint(ruvoTint(state.tint))
		}
	}
}
