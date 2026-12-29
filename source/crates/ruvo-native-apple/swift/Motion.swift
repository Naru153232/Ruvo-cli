// 加速度、ジャイロ、磁気、姿勢、気圧、歩数。値は "motion" のイベントで続けて届く。
import CoreMotion
import Foundation

private func vector(_ x: Double, _ y: Double, _ z: Double) -> [String: Any] {
	return ["x": x, "y": y, "z": z]
}

final class MotionModule: NativeModule {
	let name = "motion"
	private let manager = CMMotionManager()
	private let altimeter = CMAltimeter()
	private let pedometer = CMPedometer()
	/// 値を受け取るキュー。UI を止めないよう、メインキューは使わない。
	private let queue: OperationQueue = {
		let queue = OperationQueue()

		queue.maxConcurrentOperationCount = 1
		queue.qualityOfService = .userInteractive
		return queue
	}()

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "availability":
			reply.ok([
				"accelerometer": manager.isAccelerometerAvailable,
				"gyroscope": manager.isGyroAvailable,
				"magnetometer": manager.isMagnetometerAvailable,
				"deviceMotion": manager.isDeviceMotionAvailable,
				"altimeter": CMAltimeter.isRelativeAltitudeAvailable(),
				"pedometer": CMPedometer.isStepCountingAvailable(),
			])
		case "start":
			start(args, reply)
		case "stop":
			stop(args.string("sensor") ?? "")
			reply.ok(nil)
		case "stopAll":
			for sensor in ["accelerometer", "gyroscope", "magnetometer", "deviceMotion", "altimeter", "pedometer"] {
				stop(sensor)
			}

			reply.ok(nil)
		case "pedometerQuery":
			query(args, reply)
		default:
			reply.fail(.invalid)
		}
	}

	/// 値を送り始める。間隔は 10 ミリ秒から 1 秒。
	private func start(_ args: Args, _ reply: Reply) {
		let interval = min(max(args.double("interval") ?? 100, 10), 1000) / 1000
		let sensor = args.string("sensor") ?? ""
		let send = { (data: [String: Any]) in Bridge.emit("motion", sensor, data) }

		switch sensor {
		case "accelerometer":
			guard manager.isAccelerometerAvailable else {
				return reply.fail(.unavailable)
			}

			manager.accelerometerUpdateInterval = interval
			manager.startAccelerometerUpdates(to: queue) { data, _ in
				guard let value = data?.acceleration else {
					return
				}

				send(vector(value.x, value.y, value.z))
			}
		case "gyroscope":
			guard manager.isGyroAvailable else {
				return reply.fail(.unavailable)
			}

			manager.gyroUpdateInterval = interval
			manager.startGyroUpdates(to: queue) { data, _ in
				guard let value = data?.rotationRate else {
					return
				}

				send(vector(value.x, value.y, value.z))
			}
		case "magnetometer":
			guard manager.isMagnetometerAvailable else {
				return reply.fail(.unavailable)
			}

			manager.magnetometerUpdateInterval = interval
			manager.startMagnetometerUpdates(to: queue) { data, _ in
				guard let value = data?.magneticField else {
					return
				}

				send(vector(value.x, value.y, value.z))
			}
		case "deviceMotion":
			guard manager.isDeviceMotionAvailable else {
				return reply.fail(.unavailable)
			}

			manager.deviceMotionUpdateInterval = interval
			manager.startDeviceMotionUpdates(to: queue) { data, _ in
				guard let motion = data else {
					return
				}

				let attitude = motion.attitude

				send([
					"attitude": ["roll": attitude.roll, "pitch": attitude.pitch, "yaw": attitude.yaw],
					"gravity": vector(motion.gravity.x, motion.gravity.y, motion.gravity.z),
					"userAcceleration": vector(motion.userAcceleration.x, motion.userAcceleration.y, motion.userAcceleration.z),
					"rotationRate": vector(motion.rotationRate.x, motion.rotationRate.y, motion.rotationRate.z),
					"heading": motion.heading >= 0 ? motion.heading : NSNull(),
				])
			}
		case "altimeter":
			guard CMAltimeter.isRelativeAltitudeAvailable() else {
				return reply.fail(.unavailable)
			}

			altimeter.startRelativeAltitudeUpdates(to: queue) { data, _ in
				guard let data = data else {
					return
				}

				send(["relativeAltitude": data.relativeAltitude.doubleValue, "pressure": data.pressure.doubleValue])
			}
		case "pedometer":
			guard CMPedometer.isStepCountingAvailable() else {
				return reply.fail(.unavailable)
			}

			pedometer.startUpdates(from: args.date("from") ?? Date()) { data, error in
				if let data = data {
					send(Self.describe(data))
				} else if (error as NSError?)?.code == Int(CMErrorMotionActivityNotAuthorized.rawValue) {
					Bridge.emit("motion", "error", ["sensor": sensor, "code": "denied"])
				}
			}
		default:
			return reply.fail(.invalid)
		}

		reply.ok(nil)
	}

	private func stop(_ sensor: String) {
		switch sensor {
		case "accelerometer":
			manager.stopAccelerometerUpdates()
		case "gyroscope":
			manager.stopGyroUpdates()
		case "magnetometer":
			manager.stopMagnetometerUpdates()
		case "deviceMotion":
			manager.stopDeviceMotionUpdates()
		case "altimeter":
			altimeter.stopRelativeAltitudeUpdates()
		case "pedometer":
			pedometer.stopUpdates()
		default:
			break
		}
	}

	private static func describe(_ data: CMPedometerData) -> [String: Any] {
		return [
			"start": millis(data.startDate),
			"end": millis(data.endDate),
			"steps": data.numberOfSteps.intValue,
			"distance": data.distance?.doubleValue ?? NSNull(),
			"floorsAscended": data.floorsAscended?.intValue ?? NSNull(),
			"floorsDescended": data.floorsDescended?.intValue ?? NSNull(),
		]
	}

	/// 過去の歩数。OS は 7 日前までしか保持しない。
	private func query(_ args: Args, _ reply: Reply) {
		guard CMPedometer.isStepCountingAvailable() else {
			return reply.fail(.unavailable)
		}

		guard let start = args.date("start"), let end = args.date("end"), end > start else {
			return reply.fail(.invalid)
		}

		pedometer.queryPedometerData(from: start, to: end) { data, error in
			if let data = data {
				reply.ok(Self.describe(data))
			} else if (error as NSError?)?.code == Int(CMErrorMotionActivityNotAuthorized.rawValue) {
				reply.fail(.denied)
			} else {
				reply.fail(.io)
			}
		}
	}
}
