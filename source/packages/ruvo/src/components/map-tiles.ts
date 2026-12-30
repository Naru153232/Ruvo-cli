// タイル画像で描く地図。OS の地図がない環境と、Google などの提供元を選んだときに使う。
// 画像と View だけで作るので、どの OS でも同じように動く。
import { Canvas } from "ruvo/canvas";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, Component, ElementProps, GestureEvent, LayoutEvent, PointerEvent,
} from "ruvo/jsx-runtime";
import { systemLocale } from "ruvo/locale";
import type { Coordinate, MapMarker, MapPolyline, MapRegion, MapType } from "ruvo/map";
import { Network } from "ruvo/network";
import { PanResponder } from "ruvo/pan-responder";
import { useEffect, useRef, useState } from "ruvo/state";

/**
 * 地図の提供元。`"native"` は OS の地図で、ない環境では OpenStreetMap になる。
 * `google` と `tiles` は、利用者が自分の鍵と利用条件で使う。
 */
export type MapProvider =
	| "native"
	| "openstreetmap"
	| {
		/** Google Maps Platform の Map Tiles API の鍵。 */
		google: string;
		/** 地図の文字の言語。省略すると端末の言語。 */
		language?: string;
		/** 国や地域の 2 文字。省略すると言語の地域か `US`。 */
		region?: string;
	}
	| {
		/** `{z}` `{x}` `{y}` を含む 256px のタイルの URL。 */
		tiles: string;
		/** 航空写真のタイル。`mapType` が `"standard"` 以外のときに使う。 */
		satelliteTiles?: string;
		/** 地図の上に必ず出す、提供元の表示。 */
		attribution: string;
		/** タイルがある最大の段階。省略すると 19。 */
		maxZoom?: number;
	};

export type TiledMapProps = {
	provider: Exclude<MapProvider, "native">;
	region: MapRegion | null;
	camera: (Coordinate & { zoom: number }) | null;
	markers: MapMarker[];
	polylines: MapPolyline[];
	mapType: MapType;
	userLocation?: Coordinate;
	interactive: boolean;
	onRegionChange?: (region: MapRegion & { zoom: number }) => void;
	onMarkerPress?: (id: string) => void;
	onPress?: (at: Coordinate) => void;
	fallback?: Child;
	style?: ElementProps["view"]["style"];
};

type Camera = Coordinate & { zoom: number };
type Size = { width: number; height: number };
type Source = { url: string; maxZoom: number; attribution: string; google?: { key: string; session: string } };

const TILE = 256;
const OSM = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
const GOOGLE = "https://tile.googleapis.com";
/** 指がこれより動かなければ、押したとみなす。 */
const SLOP = 8;
/** 目印の丸を押せる半径。 */
const HIT = 20;

/** 取得済みの Google のセッション。期限は約 2 週間なので、起動中は使い回す。 */
const sessions = new Map<string, string>();

function clamp(value: number, min: number, max: number): number {
	return Math.min(max, Math.max(min, value));
}

/** 緯度と経度を、段階 `zoom` の世界の上の px にする(Web メルカトル)。 */
function project(at: Coordinate, zoom: number): { x: number; y: number } {
	const world = TILE * 2 ** zoom;
	const sin = Math.sin((clamp(at.latitude, -85.0511, 85.0511) * Math.PI) / 180);

	return {
		x: ((at.longitude + 180) / 360) * world,
		y: (0.5 - Math.log((1 + sin) / (1 - sin)) / (4 * Math.PI)) * world,
	};
}

/** `project` の逆。経度は -180 から 180 に直す。 */
function unproject(x: number, y: number, zoom: number): Coordinate {
	const world = TILE * 2 ** zoom;
	const n = Math.PI * (1 - (2 * clamp(y, 0, world)) / world);
	const longitude = ((((x / world) * 360) % 360) + 360) % 360 - 180;

	return { latitude: (Math.atan(Math.sinh(n)) * 180) / Math.PI, longitude };
}

/** 左右がつながる世界で、中心から近い方の差にする。 */
function around(delta: number, world: number): number {
	return delta - Math.round(delta / world) * world;
}

/** 指定の範囲が収まるカメラ。 */
function fit(region: MapRegion, size: Size): Camera {
	const top = project({ latitude: region.latitude + region.latitudeDelta / 2, longitude: 0 }, 0).y;
	const bottom = project({ latitude: region.latitude - region.latitudeDelta / 2, longitude: 0 }, 0).y;
	const zoomX = Math.log2((size.width * 360) / (TILE * region.longitudeDelta));
	const zoomY = Math.log2(size.height / Math.max(bottom - top, 1e-9));

	return {
		latitude: region.latitude,
		longitude: region.longitude,
		zoom: clamp(Math.min(zoomX, zoomY), 0, 20),
	};
}

/** 画面の中の位置(左上から)を座標にする。 */
function coordinateAt(camera: Camera, size: Size, x: number, y: number): Coordinate {
	const center = project(camera, camera.zoom);

	return unproject(center.x + x - size.width / 2, center.y + y - size.height / 2, camera.zoom);
}

/** 座標を画面の中の位置にする。 */
function pointOf(camera: Camera, size: Size, at: Coordinate): { x: number; y: number } {
	const center = project(camera, camera.zoom);
	const point = project(at, camera.zoom);

	return {
		x: size.width / 2 + around(point.x - center.x, TILE * 2 ** camera.zoom),
		y: size.height / 2 + point.y - center.y,
	};
}

/** 見えている範囲。 */
function visible(camera: Camera, size: Size): MapRegion & { zoom: number } {
	const top = coordinateAt(camera, size, size.width / 2, 0).latitude;
	const bottom = coordinateAt(camera, size, size.width / 2, size.height).latitude;

	return {
		latitude: camera.latitude,
		longitude: camera.longitude,
		latitudeDelta: top - bottom,
		longitudeDelta: Math.min(360, (size.width * 360) / (TILE * 2 ** camera.zoom)),
		zoom: camera.zoom,
	};
}

/** Google のセッションを作る。 */
function createSession(key: string, body: string, done: (session: string | null) => void): () => void {
	const known = sessions.get(key + body);

	if (known !== undefined) {
		done(known);
		return () => {};
	}

	const task = Network.request(`${GOOGLE}/v1/createSession?key=${encodeURIComponent(key)}`, {
		method: "POST",
		headers: { "content-type": "application/json" },
		body,
	});

	task.then((response) => {
		const session = response.ok ? (response.json() as { session?: unknown }).session : null;

		if (typeof session === "string") {
			sessions.set(key + body, session);
			done(session);
		} else {
			console.error(`MapView: Google rejected the map session (${response.status})`);
			done(null);
		}
	}).catch(() => done(null));

	return () => task.cancel();
}

/** 提供元からタイルの URL を決める。Google はセッションができるまで `null`、失敗は `false`。 */
function useSource(provider: TiledMapProps["provider"], mapType: MapType): Source | null | false {
	const google = typeof provider === "object" && "google" in provider ? provider : null;
	const locale = google?.language ?? systemLocale() ?? "en-US";
	const body = google
		? JSON.stringify({
			mapType: mapType === "standard" ? "roadmap" : "satellite",
			language: locale,
			region: google.region ?? (/-([A-Z]{2})\b/.exec(locale)?.[1] ?? "US"),
			...(mapType === "hybrid" ? { layerTypes: ["layerRoadmap"], overlay: false } : {}),
		})
		: "";
	const key = google?.google ?? "";
	const [state, setState] = useState<{ id: string; session: string | null } | null>(null);

	useEffect(() => {
		if (!google || !key) {
			return undefined;
		}

		return createSession(key, body, (session) => setState({ id: key + body, session }));
	}, [key, body]);

	if (google) {
		if (!key) {
			return false;
		}

		if (state?.id !== key + body) {
			return null;
		}

		if (state.session === null) {
			return false;
		}

		return {
			url: `${GOOGLE}/v1/2dtiles/{z}/{x}/{y}?session=${state.session}&key=${encodeURIComponent(key)}`,
			maxZoom: 20,
			attribution: "",
			google: { key, session: state.session },
		};
	}

	if (typeof provider === "object" && "tiles" in provider) {
		return {
			url: mapType === "standard" ? provider.tiles : provider.satelliteTiles ?? provider.tiles,
			maxZoom: provider.maxZoom ?? 19,
			attribution: provider.attribution,
		};
	}

	return { url: OSM, maxZoom: 19, attribution: "© OpenStreetMap contributors" };
}

/** Google の利用条件で表示する、見えている範囲のデータの出どころ。 */
function useCopyright(source: Source | null | false, view: (MapRegion & { zoom: number }) | null): string {
	const [text, setText] = useState("");
	const google = source ? source.google : undefined;
	let query = "";

	if (google && view) {
		const bound = (value: number, limit: number) => clamp(value, -limit, limit).toFixed(2);
		const half = view.longitudeDelta / 2;
		const wrap = (value: number) => ((value + 540) % 360) - 180;
		const all = view.longitudeDelta >= 360;

		query = `session=${google.session}&key=${encodeURIComponent(google.key)}`
			+ `&zoom=${Math.round(view.zoom)}`
			+ `&north=${bound(view.latitude + view.latitudeDelta / 2, 90)}`
			+ `&south=${bound(view.latitude - view.latitudeDelta / 2, 90)}`
			+ `&east=${bound(all ? 180 : wrap(view.longitude + half), 180)}`
			+ `&west=${bound(all ? -180 : wrap(view.longitude - half), 180)}`;
	}

	useEffect(() => {
		if (!query) {
			return undefined;
		}

		const task = Network.request(`${GOOGLE}/tile/v1/viewport?${query}`);

		task.then((response) => {
			const value = response.ok ? (response.json() as { copyright?: unknown }).copyright : null;

			if (typeof value === "string") {
				setText(value);
			}
		}).catch(() => {});

		return () => task.cancel();
	}, [query]);

	return text;
}

/** 見えている分のタイル。 */
function tiles(source: Source, camera: Camera, size: Size): Child[] {
	const level = clamp(Math.round(camera.zoom), 0, source.maxZoom);
	const scale = 2 ** (camera.zoom - level);
	const count = 2 ** level;
	const center = project(camera, level);
	const left = center.x - size.width / 2 / scale;
	const top = center.y - size.height / 2 / scale;
	const list: Child[] = [];
	const lastX = Math.floor((left + size.width / scale) / TILE);
	const lastY = Math.min(count - 1, Math.floor((top + size.height / scale) / TILE));

	for (let y = Math.max(0, Math.floor(top / TILE)); y <= lastY; y += 1) {
		for (let x = Math.floor(left / TILE); x <= lastX; x += 1) {
			const column = ((x % count) + count) % count;

			list.push(jsx("image", {
				src: source.url.replace("{z}", String(level)).replace("{x}", String(column))
					.replace("{y}", String(y)),
				alt: "",
				style: {
					position: "absolute",
					left: `${(x * TILE - left) * scale}px`,
					top: `${(y * TILE - top) * scale}px`,
					// 継ぎ目の線が出ないように、少し重ねる。
					width: `${TILE * scale + 0.5}px`,
					height: `${TILE * scale + 0.5}px`,
				},
				pointerEvents: "none",
			}, `${level}/${x}/${y}`));
		}
	}

	return list;
}

/** 線を Canvas の折れ線にする。日付変更線をまたいでも、短い方を結ぶ。 */
function lineCommand(line: MapPolyline, camera: Camera, size: Size) {
	const world = TILE * 2 ** camera.zoom;
	let previous: number | null = null;
	const points = line.points.map((at) => {
		const point = pointOf(camera, size, at);
		const x: number = previous === null ? point.x : previous + around(point.x - previous, world);

		previous = x;
		return [x, point.y] as const;
	});

	return {
		type: "polygon" as const,
		points,
		closed: false,
		stroke: line.color ?? "#007aff",
		strokeWidth: clamp(line.width ?? 4, 0.5, 100),
	};
}

/** 丸い点。目印と現在地に使う。 */
function dot(x: number, y: number, radius: number, color: string) {
	return {
		position: "absolute",
		left: `${x - radius}px`,
		top: `${y - radius}px`,
		width: `${radius * 2}px`,
		height: `${radius * 2}px`,
		"border-radius": `${radius}px`,
		"background-color": color,
		border: "2px solid #ffffff",
	};
}

/** 指の操作で使う、最新の値。 */
type Live = {
	props: TiledMapProps;
	size: Size;
	camera: Camera;
	move: (camera: Camera) => void;
	settle: (camera: Camera) => void;
	select: (id: string | null) => void;
};

/** 移動と、押した場所の判定。 */
function createGestures(live: { current: Live | null }) {
	let start: Camera | null = null;
	let began = 0;
	let pinched = false;
	let base = 0;

	const pan = PanResponder.create({
		onStartShouldSetPanResponder: () => true,
		onPanResponderTerminationRequest: () => live.current?.props.interactive === false,
		onPanResponderGrant: () => {
			start = live.current?.camera ?? null;
			began = Date.now();
			pinched = false;
		},
		onPanResponderMove: (_event, state) => {
			const now = live.current;

			if (!now || !start || !now.props.interactive || pinched || state.numberActiveTouches > 1
				|| Math.hypot(state.dx, state.dy) < SLOP) {
				return;
			}

			const center = project(start, start.zoom);

			now.move({
				...unproject(center.x - state.dx, center.y - state.dy, start.zoom),
				zoom: start.zoom,
			});
		},
		onPanResponderRelease: (event: PointerEvent, state) => {
			const now = live.current;

			if (!now) {
				return;
			}

			if (!pinched && Math.hypot(state.dx, state.dy) < SLOP) {
				if (Date.now() - began < 600) {
					tap(now, event.offsetX, event.offsetY);
				}

				return;
			}

			if (now.props.interactive) {
				now.settle(now.camera);
			}
		},
	});

	return {
		...pan.panHandlers,
		onGestureStart: (event: GestureEvent) => {
			if (live.current?.props.interactive) {
				event.preventDefault();
				pinched = true;
				base = live.current.camera.zoom;
			}
		},
		onGestureChange: (event: GestureEvent) => {
			const now = live.current;

			if (now?.props.interactive && event.scale > 0) {
				now.move({ ...now.camera, zoom: clamp(base + Math.log2(event.scale), 0, 20) });
			}
		},
		onGestureEnd: () => {
			const now = live.current;

			if (now?.props.interactive) {
				now.settle(now.camera);
			}
		},
	};
}

/** 押した位置が目印なら目印を、そうでなければ場所を知らせる。 */
function tap(now: Live, x: number, y: number): void {
	const { markers, onMarkerPress, onPress } = now.props;
	// 後ろの目印ほど手前に描くので、後ろから調べる。
	const hit = [...markers].reverse().find((marker) => {
		const point = pointOf(now.camera, now.size, marker);

		return Math.hypot(point.x - x, point.y - 10 - y) <= HIT;
	});

	now.select(hit?.id ?? null);

	if (hit) {
		onMarkerPress?.(hit.id);
	} else {
		onPress?.(coordinateAt(now.camera, now.size, x, y));
	}
}

/** タイル画像の地図。 */
export const TiledMap: Component<TiledMapProps> = (props) => {
	const {
		provider, region, camera, markers, polylines, mapType, userLocation, interactive,
		onRegionChange, onMarkerPress, fallback, style,
	} = props;
	const [size, setSize] = useState<Size>({ width: 0, height: 0 });
	const [selected, select] = useState<string | null>(null);
	// アプリが指定を変えるまで、利用者が動かした位置を保つ。
	const target = JSON.stringify([region, camera]);
	const [moved, setMoved] = useState<{ target: string; camera: Camera; idle: boolean } | null>(null);
	const sized = size.width > 0 && size.height > 0;
	const own = moved?.target === target ? moved : null;
	const shown: Camera = own?.camera
		?? (region && sized ? fit(region, size) : camera ?? { latitude: 0, longitude: 0, zoom: 1 });
	const source = useSource(provider, mapType);
	const still = own === null || own.idle;
	const copyright = useCopyright(source, sized && still ? visible(shown, size) : null);
	const live = useRef<Live | null>(null);
	const handlers = useRef<ReturnType<typeof createGestures> | null>(null);

	/** 動きが止まったカメラを保って知らせる。 */
	const settle = (next: Camera) => {
		setMoved({ target, camera: next, idle: true });
		live.current!.camera = next;
		onRegionChange?.(visible(next, size));
	};

	live.current = {
		props,
		size,
		camera: shown,
		move: (next) => {
			live.current!.camera = next;
			setMoved({ target, camera: next, idle: false });
		},
		settle,
		select,
	};
	handlers.current ??= createGestures(live);

	if (source === false) {
		return jsx("view", { style, children: fallback });
	}

	const fill = { position: "absolute", left: "0px", top: "0px", width: "100%", height: "100%" };
	const layers: Child[] = [];

	if (sized && source) {
		layers.push(...tiles(source, shown, size));

		if (polylines.length > 0) {
			layers.push(jsx(Canvas, {
				style: fill,
				pointerEvents: "none",
				commands: polylines.map((line) => lineCommand(line, shown, size)),
			}, "lines"));
		}

		if (userLocation) {
			const point = pointOf(shown, size, userLocation);

			layers.push(jsx("view", {
				style: dot(point.x, point.y, 8, "#007aff"), pointerEvents: "none",
			}, "user"));
		}

		for (const marker of markers) {
			const point = pointOf(shown, size, marker);

			layers.push(jsx("view", {
				style: dot(point.x, point.y - 10, 10, marker.color ?? "#ff3b30"),
				pointerEvents: "none",
				role: "button",
				"aria-label": marker.title ?? marker.id,
				onAccessibilityTap: () => {
					select(marker.id);
					onMarkerPress?.(marker.id);
				},
			}, `marker-${marker.id}`));

			if (selected === marker.id && marker.title) {
				layers.push(jsx("view", {
					style: {
						position: "absolute", left: `${point.x - 80}px`, top: `${point.y - 46}px`,
						width: "160px", "align-items": "center",
					},
					pointerEvents: "none",
					children: jsx("text", {
						style: {
							padding: "2px 8px", "border-radius": "6px", "font-size": "12px",
							color: "#000000", "background-color": "#ffffff",
						},
						children: marker.title,
					}),
				}, "title"));
			}
		}
	}

	const note = (side: "left" | "right", text: string) => jsx("text", {
		style: {
			position: "absolute", [side]: "0px", bottom: "0px", padding: "1px 4px",
			"font-size": "10px", color: "#000000", "background-color": "rgba(255, 255, 255, 0.75)",
		},
		children: text,
	}, `note-${side}`);
	const zoomBy = (step: number) => settle({ ...shown, zoom: clamp(Math.round(shown.zoom) + step, 0, 20) });
	const button = (label: string, name: string, step: number) => jsx("button", {
		style: {
			width: "32px", height: "32px", padding: "0px", "font-size": "18px", color: "#000000",
			"background-color": "#ffffff", border: "1px solid #cccccc", "border-radius": "6px",
		},
		"aria-label": name,
		onClick: () => zoomBy(step),
		children: label,
	}, name);
	const attribution = source && source.google ? copyright : source ? source.attribution : "";

	return jsx("view", {
		style: {
			...(typeof style === "object" && style ? style : {}),
			position: "relative", overflow: "hidden", "background-color": "#e5e3df",
		},
		onLayout: (event: LayoutEvent) => setSize({ width: event.width, height: event.height }),
		children: [
			jsx("view", { ...handlers.current, style: fill, children: layers }, "map"),
			// ピンチのできないマウスの環境のために、拡大と縮小のボタンを置く。
			interactive
				? jsx("view", {
					style: { position: "absolute", right: "8px", top: "8px", gap: "4px" },
					children: [button("+", "Zoom in", 1), button("−", "Zoom out", -1)],
				}, "zoom")
				: null,
			source && source.google ? note("left", "Google Maps") : null,
			attribution ? note("right", attribution) : null,
		],
	});
};
