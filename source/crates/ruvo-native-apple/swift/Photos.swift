// 写真ライブラリへの保存と、OS の写真選択画面。
//
// iOS は PHPickerViewController、macOS はファイルの選択画面で画像を選ぶ。
import Photos
import UniformTypeIdentifiers

#if os(iOS)
import PhotosUI
import UIKit
#else
import AppKit
import ImageIO
#endif

/// 一度に返す画像の合計の上限。結果は 4 MiB の JSON に収める。
private let photoBytes = 2_800_000

#if os(iOS)
/// 画像を長辺 limit 以下に縮め、JPEG にする。
private func shrink(_ image: UIImage, limit: CGFloat, quality: CGFloat) -> Data? {
	let longest = max(image.size.width, image.size.height)
	let scale = longest > limit ? limit / longest : 1
	let size = CGSize(width: (image.size.width * scale).rounded(), height: (image.size.height * scale).rounded())
	let format = UIGraphicsImageRendererFormat.default()

	format.scale = 1
	let resized = UIGraphicsImageRenderer(size: size, format: format).image { _ in
		image.draw(in: CGRect(origin: .zero, size: size))
	}

	return resized.jpegData(compressionQuality: quality)
}
#else
/// 画像ファイルを読み、向きを直して長辺 limit 以下の JPEG にする。
private func convert(_ url: URL, limit: CGFloat, quality: CGFloat) -> [String: Any]? {
	guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
		let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
		let width = (properties[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue,
		let height = (properties[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue
	else {
		return nil
	}

	let thumbnail: [CFString: Any] = [
		kCGImageSourceCreateThumbnailFromImageAlways: true,
		kCGImageSourceCreateThumbnailWithTransform: true,
		kCGImageSourceThumbnailMaxPixelSize: Int(min(limit, CGFloat(max(width, height)))),
	]

	guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, thumbnail as CFDictionary),
		let canvas = CGContext(
			data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
			space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
	else {
		return nil
	}

	let bounds = CGRect(x: 0, y: 0, width: image.width, height: image.height)

	// JPEG は透明を持てないので、白の上に重ねる。
	canvas.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
	canvas.fill(bounds)
	canvas.draw(image, in: bounds)

	let data = NSMutableData()

	guard let opaque = canvas.makeImage(),
		let destination = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil)
	else {
		return nil
	}

	CGImageDestinationAddImage(destination, opaque, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)

	guard CGImageDestinationFinalize(destination) else {
		return nil
	}

	// 向きが 5 から 8 の写真は、幅と高さが入れ替わる。
	let turned = ((properties[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1) >= 5

	return [
		"name": url.deletingPathExtension().lastPathComponent,
		"type": "image/jpeg",
		"originalWidth": turned ? height : width, "originalHeight": turned ? width : height,
		"data": (data as Data).base64EncodedString(),
	]
}
#endif

/// base64 の合計が上限を超えなければ返す。
private func send(_ photos: [[String: Any]], _ reply: Reply) {
	let total = photos.reduce(0) { $0 + (($1["data"] as? String)?.utf8.count ?? 0) }

	if total > photoBytes * 4 / 3 {
		return reply.fail(.tooLarge)
	}

	reply.ok(photos)
}

/// 画像として読める中身か。
private func isImage(_ data: Data) -> Bool {
	#if os(iOS)
	return UIImage(data: data) != nil
	#else
	return NSImage(data: data) != nil
	#endif
}

final class PhotosModule: NSObject, NativeModule {
	let name = "photos"
	/// 選択画面の返事と指定。同時に一つだけ。
	fileprivate var picking: (reply: Reply, limit: CGFloat, quality: CGFloat)?

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		let level: PHAccessLevel = args.string("access") == "addOnly" ? .addOnly : .readWrite

		switch method {
		case "status":
			reply.ok(permission(PHPhotoLibrary.authorizationStatus(for: level).rawValue))
		case "requestAccess":
			PHPhotoLibrary.requestAuthorization(for: level) { status in
				reply.ok(permission(status.rawValue))
			}
		case "save":
			save(args, reply)
		case "pick":
			pick(args, reply)
		default:
			reply.fail(.invalid)
		}
	}

	/// base64 の画像か動画を写真ライブラリに加える。追加だけの許可で足りる。
	private func save(_ args: Args, _ reply: Reply) {
		guard let encoded = args.string("data"), let data = Data(base64Encoded: encoded) else {
			return reply.fail(.invalid)
		}

		let video = args.string("kind") == "video"
		var file: URL?

		if video {
			let name = (args.string("extension") ?? "mp4").filter { $0.isLetter || $0.isNumber }
			let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + "." + name)

			guard (try? data.write(to: url)) != nil else {
				return reply.fail(.io)
			}

			file = url
		} else if !isImage(data) {
			return reply.fail(.invalid)
		}

		var created: String?

		PHPhotoLibrary.shared().performChanges({
			let request = PHAssetCreationRequest.forAsset()

			if let file = file {
				request.addResource(with: .video, fileURL: file, options: nil)
			} else {
				request.addResource(with: .photo, data: data, options: nil)
			}

			created = request.placeholderForCreatedAsset?.localIdentifier
		}) { success, _ in
			if let file = file {
				try? FileManager.default.removeItem(at: file)
			}

			if success {
				reply.ok(["id": created.map { $0 as Any } ?? NSNull()])
			} else {
				let status = PHPhotoLibrary.authorizationStatus(for: .addOnly)
				let denied = status == .denied || status == .restricted

				reply.fail(denied ? .denied : .io)
			}
		}
	}

	#if os(iOS)
	/// OS の選択画面を開く。この画面は写真の許可なしで使え、選んだものだけが渡る。
	private func pick(_ args: Args, _ reply: Reply) {
		let limit = CGFloat(min(max(args.double("maxDimension") ?? 2048, 64), 4096))
		let quality = CGFloat(min(max(args.double("quality") ?? 0.85, 0.1), 1))
		let count = min(max(args.int("limit") ?? 1, 0), 10)

		DispatchQueue.main.async {
			guard self.picking == nil, let presenter = Bridge.presenter() else {
				return reply.fail(.busy)
			}

			var configuration = PHPickerConfiguration()

			configuration.filter = .images
			configuration.selectionLimit = count
			let picker = PHPickerViewController(configuration: configuration)

			picker.delegate = self
			self.picking = (reply, limit, quality)
			reply.onCancel = { [weak self, weak picker] in
				DispatchQueue.main.async {
					picker?.dismiss(animated: true)
					self?.picking = nil
				}
			}
			presenter.present(picker, animated: true)
		}
	}
	#else
	/// ファイルの選択画面を開く。写真ライブラリの許可は要らず、選んだものだけが渡る。
	private func pick(_ args: Args, _ reply: Reply) {
		let limit = CGFloat(min(max(args.double("maxDimension") ?? 2048, 64), 4096))
		let quality = CGFloat(min(max(args.double("quality") ?? 0.85, 0.1), 1))
		let count = min(max(args.int("limit") ?? 1, 0), 10)

		DispatchQueue.main.async {
			guard self.picking == nil else {
				return reply.fail(.busy)
			}

			let panel = NSOpenPanel()

			panel.allowedContentTypes = [.image]
			panel.allowsMultipleSelection = count != 1
			panel.canChooseDirectories = false
			self.picking = (reply, limit, quality)
			reply.onCancel = { [weak self, weak panel] in
				DispatchQueue.main.async {
					panel?.cancel(nil)
					self?.picking = nil
				}
			}
			panel.begin { response in
				self.picking = nil

				guard response == .OK else {
					return reply.fail(.cancelled)
				}

				let urls = count > 0 ? Array(panel.urls.prefix(count)) : panel.urls

				DispatchQueue.global(qos: .userInitiated).async {
					let photos = urls.compactMap { convert($0, limit: limit, quality: quality) }

					if photos.count != urls.count {
						return reply.fail(.corrupt)
					}

					send(photos, reply)
				}
			}
		}
	}
	#endif
}

#if os(iOS)
extension PhotosModule: PHPickerViewControllerDelegate {
	func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
		picker.dismiss(animated: true)

		guard let (reply, limit, quality) = picking else {
			return
		}

		picking = nil

		if results.isEmpty {
			return reply.fail(.cancelled)
		}

		let group = DispatchGroup()
		let lock = NSLock()
		var images: [Int: [String: Any]] = [:]

		for (index, result) in results.enumerated() {
			group.enter()
			result.itemProvider.loadObject(ofClass: UIImage.self) { object, _ in
				defer { group.leave() }

				guard let image = object as? UIImage, let data = shrink(image, limit: limit, quality: quality) else {
					return
				}

				let item: [String: Any] = [
					"name": result.itemProvider.suggestedName ?? "image",
					"type": "image/jpeg",
					"originalWidth": Int(image.size.width), "originalHeight": Int(image.size.height),
					"data": data.base64EncodedString(),
				]

				lock.lock()
				images[index] = item
				lock.unlock()
			}
		}

		group.notify(queue: .global(qos: .userInitiated)) {
			send(images.keys.sorted().compactMap { images[$0] }, reply)
		}
	}
}
#endif
