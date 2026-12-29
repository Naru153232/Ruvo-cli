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

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		DispatchQueue.main.async {
			self.run(method, args, reply)
		}
	}

	private func run(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "device":
			reply.ok(device())
		case "app":
			let info = Bundle.main.infoDictionary ?? [:]

			reply.ok([
				"identifier": Bundle.main.bundleIdentifier ?? "",
				"version": info["CFBundleShortVersionString"] as? String ?? "",
				"build": info["CFBundleVersion"] as? String ?? "",
			])
		case "openSettings":
			// アプリごとの画面はないので、許可を変えるプライバシーの画面を開く。
			open("x-apple.systempreferences:com.apple.preference.security?Privacy", reply)
		case "openURL":
			let text = args.string("url") ?? ""
			let scheme = URL(string: text)?.scheme?.lowercased() ?? ""

			guard ["https", "http", "mailto", "tel", "sms", "facetime", "maps", "itms-apps"].contains(scheme) else {
				return reply.fail(.invalid)
			}

			open(text, reply)
		case "setIdleTimer":
			setIdleTimer(args.bool("disabled") == true, reply)
		case "battery":
			reply.ok(battery())
		case "power":
			reply.ok(power())
		case "connectivity":
			let probe = NWPathMonitor()

			probe.pathUpdateHandler = { path in
				probe.cancel()
				reply.ok(Self.describe(path))
			}
			probe.start(queue: DispatchQueue.global(qos: .utility))
		case "watch":
			watch(args.string("topic") ?? "", reply)
		case "unwatch":
			unwatch(args.string("topic") ?? "")
			reply.ok(nil)
		default:
			reply.fail(.unavailable)
		}
	}

	private func device() -> [String: Any] {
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

	private func open(_ text: String, _ reply: Reply) {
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

	private func watch(_ topic: String, _ reply: Reply) {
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
				let monitor = NWPathMonitor()

				monitor.pathUpdateHandler = { path in
					Bridge.emit("system", "connectivity", Self.describe(path))
				}
				monitor.start(queue: DispatchQueue.global(qos: .utility))
				self.monitor = monitor
			}
		default:
			return reply.fail(.unavailable)
		}

		reply.ok(nil)
	}

	private func unwatch(_ topic: String) {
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

	private func sendBattery() {
		let value = battery()
		let text = String(describing: value["level"]) + String(describing: value["state"])

		if text != lastBattery {
			lastBattery = text
			Bridge.emit("system", "battery", value)
		}
	}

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

	private func power() -> [String: Any] {
		var low = false
		let thermal: String

		if #available(macOS 12.0, *) {
			low = ProcessInfo.processInfo.isLowPowerModeEnabled
		}

		switch ProcessInfo.processInfo.thermalState {
		case .nominal:
			thermal = "nominal"
		case .fair:
			thermal = "fair"
		case .serious:
			thermal = "serious"
		case .critical:
			thermal = "critical"
		@unknown default:
			thermal = "unknown"
		}

		return ["lowPowerMode": low, "thermalState": thermal]
	}

	private static func describe(_ path: NWPath) -> [String: Any] {
		var kinds: [String] = []

		for (type, name) in [(NWInterface.InterfaceType.wifi, "wifi"), (.cellular, "cellular"), (.wiredEthernet, "wired")] where path.usesInterfaceType(type) {
			kinds.append(name)
		}

		return [
			"connected": path.status == .satisfied,
			"expensive": path.isExpensive,
			"constrained": path.isConstrained,
			"interfaces": kinds,
		]
	}
}
