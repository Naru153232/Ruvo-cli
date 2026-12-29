// 地図 (MapKit) を、画面に重ねる部品にする。ruvo/map の MapView が使う。
import CoreLocation
import Foundation
import MapKit

#if canImport(UIKit)
import UIKit

private typealias MapColor = UIColor
#else
import AppKit

private typealias MapColor = NSColor
#endif

private struct MapPoint: Decodable, Equatable {
	let latitude: Double
	let longitude: Double

	var coordinate: CLLocationCoordinate2D {
		return CLLocationCoordinate2D(latitude: latitude, longitude: longitude)
	}
}

private struct MapRegion: Decodable, Equatable {
	let latitude: Double
	let longitude: Double
	let latitudeDelta: Double
	let longitudeDelta: Double
}

private struct MapCamera: Decodable, Equatable {
	let latitude: Double
	let longitude: Double
	let zoom: Double
}

private struct MapMarker: Decodable, Equatable {
	let id: String
	let latitude: Double
	let longitude: Double
	let title: String?
	let color: String?
}

private struct MapLine: Decodable, Equatable {
	let points: [MapPoint]
	let color: String?
	let width: Double?
}

/// TS から届く部品の値。座標の範囲は TS が確かめてある。
private struct MapProps: Decodable {
	let region: MapRegion?
	let camera: MapCamera?
	let markers: [MapMarker]
	let polylines: [MapLine]
	let mapType: String?
	let showsUserLocation: Bool?
	let interactive: Bool?
}

private struct MapMessage: Decodable {
	let instance: Int
	let props: MapProps
}

/// 最後に指定した見せる範囲。
private struct MapTarget: Equatable {
	let region: MapRegion?
	let camera: MapCamera?
}

/// `#rrggbb` を色にする。ほかの形は nil。
private func mapColor(_ text: String?) -> MapColor? {
	guard let text = text, text.count == 7, text.hasPrefix("#"),
		let value = UInt32(text.dropFirst(), radix: 16)
	else {
		return nil
	}

	return MapColor(
		red: CGFloat((value >> 16) & 0xff) / 255,
		green: CGFloat((value >> 8) & 0xff) / 255,
		blue: CGFloat(value & 0xff) / 255,
		alpha: 1
	)
}

/// 目印一つ。
private final class RuvoPin: MKPointAnnotation {
	var marker: MapMarker?
}

/// 色と太さを持つ線。
private final class RuvoLine: MKPolyline {
	var color: MapColor?
	var width: CGFloat = 4
}

/// 大きさが決まった時点を知らせる地図。大きさがない間は、見せる範囲を正しく決められない。
private final class RuvoMapView: MKMapView {
	var sized: (() -> Void)?

	#if canImport(UIKit)
	override func layoutSubviews() {
		super.layoutSubviews()
		notify()
	}
	#else
	override func layout() {
		super.layout()
		notify()
	}
	#endif

	private func notify() {
		if bounds.width > 0 && bounds.height > 0, let run = sized {
			sized = nil
			run()
		}
	}
}

/// 地図一つと、その変化を TS に知らせる受け口。
@MainActor final class RuvoMapBox: NSObject, ViewBox, MKMapViewDelegate {
	private var map: RuvoMapView?
	private var instance = 0
	private var target: MapTarget?
	private var markers: [MapMarker] = []
	private var lines: [MapLine] = []
	private var wantsLocation = false

	#if RUVO_MAP_LOCATION
	private var location: CLLocationManager?
	#endif

	nonisolated override init() {
		super.init()
	}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(MapMessage.self, from: data) else {
			return map
		}

		let view = map ?? make()
		let props = message.props
		let next = MapTarget(region: props.region, camera: props.camera)
		let interactive = props.interactive != false

		instance = message.instance
		view.isScrollEnabled = interactive
		view.isZoomEnabled = interactive
		view.isRotateEnabled = interactive
		view.isPitchEnabled = interactive

		switch props.mapType {
		case "satellite": view.mapType = .satellite
		case "hybrid": view.mapType = .hybrid
		default: view.mapType = .standard
		}

		if markers != props.markers {
			replaceMarkers(props.markers, in: view)
		}

		if lines != props.polylines {
			replaceLines(props.polylines, in: view)
		}

		if target != next {
			let animated = target != nil

			target = next

			if view.bounds.width > 0 && view.bounds.height > 0 {
				move(animated)
			} else {
				view.sized = { [weak self] in self?.move(false) }
			}
		}

		wantsLocation = props.showsUserLocation == true
		showLocation()
		return view
	}

	private func make() -> RuvoMapView {
		let view = RuvoMapView(frame: .zero)

		view.delegate = self
		#if canImport(UIKit)
		let single = UITapGestureRecognizer(target: self, action: #selector(pressed(_:)))
		let double = UITapGestureRecognizer(target: nil, action: nil)

		// 二度押しは地図の拡大に使うので、場所を押したことにしない。
		double.numberOfTapsRequired = 2
		double.delegate = self
		single.delegate = self
		single.require(toFail: double)
		view.addGestureRecognizer(double)
		view.addGestureRecognizer(single)
		#else
		let click = NSClickGestureRecognizer(target: self, action: #selector(pressed(_:)))

		// 地図自身の操作を遅らせない。
		click.delaysPrimaryMouseButtonEvents = false
		view.addGestureRecognizer(click)
		#endif
		map = view
		return view
	}

	private func emit(_ name: String, _ value: Any) {
		Bridge.emit("map", "v\(instance)_\(name)", value)
	}

	// MARK: 見せる範囲

	/// 指定した範囲へ動かす。今の範囲とほとんど同じなら動かさない。
	private func move(_ animated: Bool) {
		guard let map = map, let target = target else {
			return
		}

		var span: MKCoordinateSpan
		let center: CLLocationCoordinate2D

		if let region = target.region {
			center = CLLocationCoordinate2D(latitude: region.latitude, longitude: region.longitude)
			span = MKCoordinateSpan(
				latitudeDelta: region.latitudeDelta, longitudeDelta: region.longitudeDelta
			)
		} else if let camera = target.camera {
			center = CLLocationCoordinate2D(latitude: camera.latitude, longitude: camera.longitude)
			// 段階 0 で、世界の一周が 256pt になる。
			let width = 360 * Double(map.bounds.width) / 256 / pow(2, camera.zoom)
			let ratio = Double(map.bounds.height / map.bounds.width)
			let height = width * ratio * cos(camera.latitude * .pi / 180)

			span = MKCoordinateSpan(latitudeDelta: height, longitudeDelta: width)
		} else {
			return
		}

		span.latitudeDelta = min(max(span.latitudeDelta, 0.0001), 180)
		span.longitudeDelta = min(max(span.longitudeDelta, 0.0001), 360)

		if isShown(center, span) {
			return
		}

		// 使えない範囲を渡すと例外になるので、地図が表せる範囲に直してから使う。
		let fitted = map.regionThatFits(MKCoordinateRegion(center: center, span: span))
		let values = [
			fitted.center.latitude, fitted.center.longitude,
			fitted.span.latitudeDelta, fitted.span.longitudeDelta,
		]

		if values.allSatisfy({ $0.isFinite }) {
			map.setRegion(fitted, animated: animated)
		}
	}

	/// アプリが onRegionChange の値を戻したときに、動かし直して揺れるのを防ぐ。
	private func isShown(_ center: CLLocationCoordinate2D, _ span: MKCoordinateSpan) -> Bool {
		guard let now = map?.region else {
			return false
		}

		let near = { (a: Double, b: Double, size: Double) in abs(a - b) <= size * 0.005 }

		return near(center.latitude, now.center.latitude, now.span.latitudeDelta)
			&& near(center.longitude, now.center.longitude, now.span.longitudeDelta)
			&& near(span.latitudeDelta, now.span.latitudeDelta, now.span.latitudeDelta)
			&& near(span.longitudeDelta, now.span.longitudeDelta, now.span.longitudeDelta)
	}

	func mapView(_ mapView: MKMapView, regionDidChangeAnimated animated: Bool) {
		let region = mapView.region
		let width = Double(mapView.bounds.width)

		// 大きさが決まる前の値は、意味を持たない。
		guard width > 0, region.span.longitudeDelta > 0, map?.sized == nil else {
			return
		}

		emit("regionChange", [
			"latitude": region.center.latitude,
			"longitude": region.center.longitude,
			"latitudeDelta": region.span.latitudeDelta,
			"longitudeDelta": region.span.longitudeDelta,
			"zoom": max(0, log2(360 * width / 256 / region.span.longitudeDelta)),
		])
	}

	// MARK: 目印と線

	/// 変わった目印だけを入れ替え、選んだ状態を残す。
	private func replaceMarkers(_ next: [MapMarker], in view: MKMapView) {
		let shown = view.annotations.compactMap { $0 as? RuvoPin }
		let kept = shown.filter { pin in pin.marker.map { next.contains($0) } == true }
		let names = Set(kept.compactMap { $0.marker?.id })

		view.removeAnnotations(shown.filter { pin in !kept.contains(where: { $0 === pin }) })
		view.addAnnotations(next.filter { !names.contains($0.id) }.map { marker in
			let pin = RuvoPin()

			pin.marker = marker
			pin.title = marker.title
			pin.coordinate = CLLocationCoordinate2D(
				latitude: marker.latitude, longitude: marker.longitude
			)
			return pin
		})
		markers = next
	}

	private func replaceLines(_ next: [MapLine], in view: MKMapView) {
		view.removeOverlays(view.overlays)

		for item in next {
			let points = item.points.map { $0.coordinate }
			let line = RuvoLine(coordinates: points, count: points.count)

			line.color = mapColor(item.color)
			line.width = CGFloat(min(max(item.width ?? 4, 0.5), 100))
			view.addOverlay(line)
		}

		lines = next
	}

	func mapView(_ mapView: MKMapView, viewFor annotation: MKAnnotation) -> MKAnnotationView? {
		// 今の位置は、OS の標準の表示にする。
		guard let pin = annotation as? RuvoPin else {
			return nil
		}

		let name = "ruvo"
		let old = mapView.dequeueReusableAnnotationView(withIdentifier: name)
		let view = old as? MKMarkerAnnotationView
			?? MKMarkerAnnotationView(annotation: pin, reuseIdentifier: name)

		view.annotation = pin
		view.markerTintColor = mapColor(pin.marker?.color)
		return view
	}

	func mapView(_ mapView: MKMapView, rendererFor overlay: MKOverlay) -> MKOverlayRenderer {
		guard let line = overlay as? RuvoLine else {
			return MKOverlayRenderer(overlay: overlay)
		}

		let renderer = MKPolylineRenderer(polyline: line)

		renderer.strokeColor = line.color ?? MapColor.systemBlue
		renderer.lineWidth = line.width
		return renderer
	}

	func mapView(_ mapView: MKMapView, didSelect view: MKAnnotationView) {
		if let marker = (view.annotation as? RuvoPin)?.marker {
			emit("markerPress", marker.id)
		}
	}

	// MARK: 場所の押下

	#if canImport(UIKit)
	@objc private func pressed(_ gesture: UITapGestureRecognizer) {
		guard let map = map else {
			return
		}

		let point = gesture.location(in: map)

		press(point, map.hitTest(point, with: nil))
	}

	private func press(_ point: CGPoint, _ hit: UIView?) {
		var view = hit

		while let current = view, current !== map {
			// 目印と、地図の上のボタンの押下は、場所の押下にしない。
			if current is MKAnnotationView || current is UIControl {
				return
			}

			view = current.superview
		}

		report(point)
	}
	#else
	@objc private func pressed(_ gesture: NSClickGestureRecognizer) {
		guard let map = map else {
			return
		}

		var view = map.hitTest(gesture.location(in: map.superview))

		while let current = view, current !== map {
			if current is MKAnnotationView || current is NSControl {
				return
			}

			view = current.superview
		}

		report(gesture.location(in: map))
	}
	#endif

	private func report(_ point: CGPoint) {
		guard let map = map else {
			return
		}

		let at = map.convert(point, toCoordinateFrom: map)

		if CLLocationCoordinate2DIsValid(at) {
			emit("press", ["latitude": at.latitude, "longitude": at.longitude])
		}
	}

	// MARK: 今の位置

	/// 許可は ruvo/location が求める。許可がないまま頼むと、地図が何も出さないだけになる。
	private func showLocation() {
		#if RUVO_MAP_LOCATION
		if wantsLocation && location == nil {
			let manager = CLLocationManager()

			location = manager
			manager.delegate = self
		}

		let isAllowed: Bool

		switch location?.authorizationStatus {
		case .authorizedAlways?: isAllowed = true
		#if canImport(UIKit)
		case .authorizedWhenInUse?: isAllowed = true
		#endif
		default: isAllowed = false
		}

		map?.showsUserLocation = wantsLocation && isAllowed
		#endif
	}
}

#if RUVO_MAP_LOCATION
extension RuvoMapBox: CLLocationManagerDelegate {
	/// 表示した後に許可を得たときも、位置を出す。
	nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
		Task { @MainActor [weak self] in
			self?.showLocation()
		}
	}
}
#endif

#if canImport(UIKit)
extension RuvoMapBox: UIGestureRecognizerDelegate {
	/// 地図自身の操作を止めない。
	func gestureRecognizer(
		_ gestureRecognizer: UIGestureRecognizer,
		shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
	) -> Bool {
		return true
	}
}
#endif
