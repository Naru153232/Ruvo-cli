// 地図を見せる部品。iOS と macOS では OS の地図 (MapKit) を重ね、ほかはタイル画像で描く。
// この部品を使うアプリだけに、MapKit の Swift を組み込む。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { TiledMap } from "ruvo/map-tiles";
import type { MapProvider } from "ruvo/map-tiles";
import { nativeAvailable, nativeView } from "ruvo/native";

export type { MapProvider } from "ruvo/map-tiles";

/** 緯度と経度。単位は度。 */
export type Coordinate = { latitude: number; longitude: number };

/** 中心と、見える範囲の高さと幅の度数。 */
export type MapRegion = Coordinate & { latitudeDelta: number; longitudeDelta: number };

export type MapMarker = Coordinate & {
	/** 目印を見分ける名前。同じ地図の中で重ねない。 */
	id: string;
	title?: string;
	/** `#rrggbb`。省略すると OS の標準の色。 */
	color?: string;
};

export type MapPolyline = {
	points: Coordinate[];
	/** `#rrggbb`。省略すると青。 */
	color?: string;
	/** 線の太さ。省略すると 4。 */
	width?: number;
};

export type MapType = "standard" | "satellite" | "hybrid";

export type MapViewProps = Omit<ElementProps["view"], "children" | "center" | "onPress"> & {
	/** 見せる範囲。枠の縦横比に合わせて、OS が少し広げる。`center` より優先する。 */
	region?: MapRegion;
	center?: Coordinate;
	/** `center` と使う大きさの段階。0 で世界全体、1 増えるごとに 2 倍。省略すると 12。 */
	zoom?: number;
	markers?: MapMarker[];
	polylines?: MapPolyline[];
	/** 省略すると `"standard"`。 */
	mapType?: MapType;
	/** 地図の提供元。省略すると `"native"` で、OS の地図がない環境では OpenStreetMap になる。 */
	provider?: MapProvider;
	/** タイル画像の地図に出す現在地。`ruvo/location` で得た値を渡す。OS の地図では使わない。 */
	userLocation?: Coordinate;
	/** OS の地図で今の位置を出す。`ruvo/location` で許可を得た後だけ表示される。 */
	showsUserLocation?: boolean;
	/** `false` で、指やマウスで動かせなくする。 */
	interactive?: boolean;
	/** 動きが止まったとき。`zoom` は `center` と使う値と同じ段階。 */
	onRegionChange?: (region: MapRegion & { zoom: number }) => void;
	/** 目印を押したとき。目印の `id` が届く。 */
	onMarkerPress?: (id: string) => void;
	/** 目印以外の場所を押したとき。 */
	onPress?: (at: Coordinate) => void;
	/** Google の鍵が使えないなど、地図を出せないときに表示するもの。 */
	fallback?: Child;
};

const SystemMap = nativeView("map", ["regionChange", "markerPress", "press"]);

/** 地図を表示できるか。空の Google の鍵のように、提供元の指定が使えないと false になる。 */
export function isMapAvailable(provider: MapProvider = "native"): boolean {
	return typeof provider !== "object" || ("google" in provider ? !!provider.google : !!provider.tiles);
}

/** 地図に置ける座標か。範囲の外の値は、OS の地図を異常終了させることがある。 */
function valid(at: Coordinate | undefined): at is Coordinate {
	return at !== undefined && Math.abs(at.latitude) <= 90 && Math.abs(at.longitude) <= 180;
}

/** 見せる範囲を確かめる。使えない指定は、ないものとして扱う。 */
function regionOf(region: MapRegion | undefined): MapRegion | null {
	if (!valid(region) || !(region.latitudeDelta > 0) || !(region.longitudeDelta > 0)) {
		return null;
	}

	return {
		latitude: region.latitude,
		longitude: region.longitude,
		latitudeDelta: Math.min(180, region.latitudeDelta),
		longitudeDelta: Math.min(360, region.longitudeDelta),
	};
}

/** 中心と段階を確かめる。 */
function cameraOf(
	center: Coordinate | undefined, zoom: number | undefined,
): (Coordinate & { zoom: number }) | null {
	if (!valid(center)) {
		return null;
	}

	const level = zoom !== undefined && Number.isFinite(zoom) ? Math.min(20, Math.max(0, zoom)) : 12;

	return { latitude: center.latitude, longitude: center.longitude, zoom: level };
}

/** 地図を見せる。大きさは CSS で決め、省略すると幅いっぱいで高さ 300px。 */
export const MapView: Component<MapViewProps> = (props) => {
	const {
		provider = "native", region, center, zoom, markers = [], polylines = [], mapType = "standard",
		userLocation, showsUserLocation = false, interactive = true, onRegionChange, onMarkerPress,
		onPress, fallback, class: given, className, ...rest
	} = props;
	const common = {
		style: { flex: 1, alignSelf: "stretch" },
		region: regionOf(region),
		camera: cameraOf(center, zoom),
		markers: markers.filter(valid),
		polylines: polylines
			.map((line) => ({ ...line, points: line.points.filter(valid) }))
			.filter((line) => line.points.length > 1),
		mapType,
		interactive,
		onRegionChange,
		onMarkerPress,
		onPress,
	};
	let children: Child = fallback;

	if (provider === "native" && nativeAvailable("map")) {
		children = jsx(SystemMap, { ...common, showsUserLocation });
	} else if (isMapAvailable(provider)) {
		children = jsx(TiledMap, {
			...common,
			provider: provider === "native" ? "openstreetmap" : provider,
			userLocation: valid(userLocation) ? userLocation : undefined,
			fallback,
		});
	}

	return jsx("view", {
		...rest,
		class: ["ruvo-map", className ?? given].filter(Boolean).join(" "),
		children,
	});
};
