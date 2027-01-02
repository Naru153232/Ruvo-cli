// macOS の端末の状態: 端末とアプリ、電池、省電力と温度、通信状態、設定と URL を開く、自動スリープ。
//
// iOS の System.swift と同じ手続きとイベントの名前を使う。ここにない手続きは使えないと答える。
// 画面の明るさは公開の API がないので、ここにはない。
import AppKit
import IOKit.ps
import IOKit.pwr_mgt
import Network

final class SystemModule: NativeModule {
	let name = "system"
	private var observers: [String: [NSObjectProtocol]] = [:]
	private var timer: Timer?
	private var lastBattery = ""
	private var monitor: NWPathMonitor?
	/// 自動スリープを止めている間の番号。
	private var assertion: IOPMAssertionID?

	/// この OS に固有の操作と、未対応の手続きへの応答を処理する。
	func runPlatform(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "openSettings":
			// アプリごとの画面はないので、許可を変えるプライバシーの画面を開く。
			open("x-apple.systempreferences:com.apple.preference.security?Privacy", reply)
		case "setIdleTimer":
			setIdleTimer(args.bool("disabled") == true, reply)
		case "battery":
			reply.ok(battery())
		default:
			reply.fail(.unavailable)
		}
	}

	/// 端末の機種、OS、言語と地域を返す。
	func device() -> [String: Any] {
		var size = 0

		sysctlbyname("hw.model", nil, &size, nil, 0)
		var buffer = [CChar](repeating: 0, count: max(size, 1))

		sysctlbyname("hw.model", &buffer, &size, nil, 0)
		let version = ProcessInfo.processInfo.operatingSystemVersion

		return [
			"model": "Mac",
			"modelIdentifier": String(cString: buffer),
			"systemName": "macOS",
			"systemVersion": "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)",
			"idiom": "mac",
			"locale": Locale.current.identifier,
			"languages": Locale.preferredLanguages,
			"timeZone": TimeZone.current.identifier,
			"isSimulator": false,
		]
	}

	/// 検査した URL を OS に渡し、開けたかを返す。
	func open(_ text: String, _ reply: Reply) {
		guard let url = URL(string: text) else {
			return reply.fail(.invalid)
		}

		if NSWorkspace.shared.open(url) {
			reply.ok(nil)
		} else {
			reply.fail(.unavailable)
		}
	}

	/// 画面の自動スリープを止める。アプリが終了すると OS が外す。
	private func setIdleTimer(_ disabled: Bool, _ reply: Reply) {
		if !disabled {
			if let held = assertion {
				IOPMAssertionRelease(held)
				assertion = nil
			}

			return reply.ok(nil)
		}

		if assertion == nil {
			var made = IOPMAssertionID(0)
			let result = IOPMAssertionCreateWithName(
				kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
				IOPMAssertionLevel(kIOPMAssertionLevelOn), "Ruvo setIdleTimerDisabled" as CFString, &made)

			guard result == kIOReturnSuccess else {
				return reply.fail(.unavailable)
			}

			assertion = made
		}

		reply.ok(nil)
	}

	/// 指定した状態の変化をイベントで知らせ始める。
	func watch(_ topic: String, _ reply: Reply) {
		switch topic {
		case "battery":
			if timer == nil {
				lastBattery = ""
				sendBattery()
				timer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
					self?.sendBattery()
				}
			}
		case "power":
			if observers[topic] == nil {
				let send: (Notification) -> Void = { [weak self] _ in
					if let self = self {
						Bridge.emit("system", "power", self.power())
					}
				}
				var names = [ProcessInfo.thermalStateDidChangeNotification]

				if #available(macOS 12.0, *) {
					names.append(.NSProcessInfoPowerStateDidChange)
				}

				observers[topic] = names.map {
					NotificationCenter.default.addObserver(forName: $0, object: nil, queue: .main, using: send)
				}
				Bridge.emit("system", "power", power())
			}
		case "connectivity":
			if monitor == nil {
				monitor = Self.watchConnectivity()
			}
		default:
			return reply.fail(.unavailable)
		}

		reply.ok(nil)
	}

	/// 指定した状態の通知を止め、監視に使った参照を手放す。
	func unwatch(_ topic: String) {
		for observer in observers.removeValue(forKey: topic) ?? [] {
			NotificationCenter.default.removeObserver(observer)
		}

		if topic == "battery" {
			timer?.invalidate()
			timer = nil
		}

		if topic == "connectivity" {
			monitor?.cancel()
			monitor = nil
		}
	}

	/// 前回から電池の状態が変わったときだけ通知する。
	private func sendBattery() {
		let value = battery()
		let text = String(describing: value["level"]) + String(describing: value["state"])

		if text != lastBattery {
			lastBattery = text
			Bridge.emit("system", "battery", value)
		}
	}

	/// 電池の残量と充電状態を返す。
	private func battery() -> [String: Any] {
		let info = IOPSCopyPowerSourcesInfo().takeRetainedValue()
		let sources = IOPSCopyPowerSourcesList(info).takeRetainedValue() as [CFTypeRef]

		for source in sources {
			guard let found = IOPSGetPowerSourceDescription(info, source)?.takeUnretainedValue() as? [String: Any],
				found[kIOPSTypeKey] as? String == kIOPSInternalBatteryType,
				let current = found[kIOPSCurrentCapacityKey] as? Int,
				let maximum = found[kIOPSMaxCapacityKey] as? Int, maximum > 0
			else {
				continue
			}

			let plugged = found[kIOPSPowerSourceStateKey] as? String == kIOPSACPowerValue
			let charging = found[kIOPSIsChargingKey] as? Bool == true
			let state = charging ? "charging" : !plugged ? "unplugged" : current >= maximum ? "full" : "unknown"

			return ["level": Double(current) / Double(maximum), "state": state]
		}

		return ["level": NSNull(), "state": "unknown"]
	}
}
