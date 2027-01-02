/**
 * Engine の描画命令を Canvas 2D で描く。文字はブラウザのフォントで描く。
 *
 * 主な機能
 * - 図形、影、文字、画像の描画
 * - クリップ、変形、まとめた半透明
 * - 色とフォントの指定の再利用
 *
 * メソッドの引数の並びは Rust 側の src/ffi.rs と一致させること。
 */

import {
	canvasFilter, clipBounds, colorMatrix, filterReach, isEven, mapOffset, widestScale,
} from "./canvas-filters.js";
import { Projector, flattened, projected } from "./projector.js";

const MAX_CACHED_COLORS = 1024;
/** 再利用用に残す中間面は 2 枚、RGBA8 換算で合計 16 MiB まで。描画中の面は含めない。 */
const MAX_CACHED_LAYERS = 2;
const MAX_CACHED_PIXELS = 4 * 1024 * 1024;
/** @type {CanvasLineCap[]} 線の端の形。番号は src/wasm/renderer.rs と一致させること。 */
const CAPS = ["butt", "round", "square"];
/** @type {CanvasLineJoin[]} 線の角の形。番号は src/wasm/renderer.rs と一致させること。 */
const JOINS = ["miter", "round", "bevel"];

/** 効果のために画面の外へ広げる画素の数の上限。中間の描画対象が大きくなりすぎないようにする。 */
const MAX_MARGIN = 512;

/** 効果のために変形を戻して描く描画対象の、1辺の画素の数の上限。超えれば円いぼかしで済ませる。 */
const MAX_LAYER = 8192;

/** @typedef {import("./canvas-filters.js").Bounds} Bounds */

/**
 * Canvas 2D の描画対象。`shadow*` は変形の影響を受けないため、影だけ手で倍率を掛ける。
 *
 * @typedef {CanvasRenderingContext2D} Context
 */

/**
 * 図形の塗り方。`matrix` は塗り方だけに掛ける変形で、楕円のグラデーションに使う。
 *
 * @typedef {object} Brush
 * @property {string | CanvasGradient} style 色かグラデーション
 * @property {[number, number, number, number, number, number] | null} matrix 変形
 */

/** 1 つの canvas に 1 画面分の命令を描く。 */
export class CanvasRenderer {
	/**
	 * 描画先を準備する。
	 *
	 * @param {HTMLCanvasElement} canvas 描画面
	 */
	constructor(canvas) {
		this.canvas = canvas;
		/** @type {Context} */
		this.context = createContext(canvas, false);
		/** @type {Context[]} 半透明のまとまりの外側の描画対象。 */
		this.parents = [];
		/** @type {Array<Bounds | null>} 切り抜きと変形を開いた時点の、面ごとの表示範囲。 */
		this.clips = [];
		/** @type {{ filters: Float32Array, margin: number }[]} 閉じていない効果と、外へ広げた画素の数。 */
		this.filters = [];
		/** @type {Float32Array[]} 閉じていない平面の、外側の座標への変形。 */
		this.projections = [];
		/** @type {Projector | null} 平面を写す描画対象。はじめて使うときに作る。 */
		this.projector = null;
		/** @type {Context[]} 使い回す中間の描画対象。 */
		this.layers = [];
		/** @type {Map<number, string>} */
		this.colors = new Map();
		/** @type {Brush} `useColor` か `useGradient` で選んだ塗り方。 */
		this.brush = { style: "#000", matrix: null };
	}

	/**
	 * 描画面の大きさを変える。中身は消えるので、呼んだ側が続けて描き直す。
	 *
	 * @param {number} width 物理ピクセルの幅
	 * @param {number} height 物理ピクセルの高さ
	 */
	resize(width, height) {
		if (this.canvas.width !== width || this.canvas.height !== height) {
			this.canvas.width = width;
			this.canvas.height = height;
			this.trim();
		}
	}

	/** 作り直せるキャッシュを捨てる。 */
	trim() {
		for (const { canvas } of this.layers) {
			canvas.width = 1;
			canvas.height = 1;
		}

		this.layers = [];
		this.projector = null;
		this.colors.clear();
	}

	/**
	 * 1 画面分の描画を始める。前回の途中で失敗していても、最初の状態に戻す。
	 *
	 * @param {number} scale 論理ピクセルあたりの物理ピクセル
	 * @param {number} background 背景色
	 */
	begin(scale, background) {
		this.context = this.parents[0] ?? this.context;
		this.parents.length = 0;
		this.clips.length = 0;
		this.filters.length = 0;
		this.projections.length = 0;
		const { context, canvas } = this;

		// reset() は古い Safari にないため、大きさの代入で状態のスタックごと初期化する。
		if (context.reset) {
			context.reset();
		} else {
			canvas.width = canvas.width;
		}

		// 0xRRGGBBAA の背景が全面を覆い隠すときは、白の下塗りを省ける。
		if ((background & 0xff) !== 0xff) {
			context.fillStyle = "#fff";
			context.fillRect(0, 0, canvas.width, canvas.height);
		}

		context.fillStyle = this.color(background);
		context.fillRect(0, 0, canvas.width, canvas.height);
		context.setTransform(scale, 0, 0, scale, 0, 0);
	}

	/**
	 * 0xRRGGBBAA を CSS の色に直す。
	 *
	 * @param {number} packed 詰めた色。符号付きで届くことがある
	 * @returns {string} CSS の色
	 */
	color(packed) {
		let css = this.colors.get(packed);

		if (css === undefined) {
			if (this.colors.size >= MAX_CACHED_COLORS) {
				this.colors.clear();
			}

			css = `#${(packed >>> 0).toString(16).padStart(8, "0")}`;
			this.colors.set(packed, css);
		}

		return css;
	}

	/**
	 * 角丸の四角形を今のパスに加える。
	 *
	 * @param {Float32Array} shape x、y、幅、高さ、左上から時計回りの角ごとの横と縦の半径
	 */
	addShape(shape) {
		const x = shape[0];
		const y = shape[1];
		const width = shape[2];
		const height = shape[3];
		const radius = shape[4];

		// 縦横や角ごとに半径が違うときだけ、左上から時計回りに 4 点を作る。
		for (let index = 5; index < shape.length; index++) {
			if (shape[index] !== radius) {
				this.context.roundRect(x, y, width, height, [
					{ x: radius, y: shape[5] },
					{ x: shape[6], y: shape[7] },
					{ x: shape[8], y: shape[9] },
					{ x: shape[10], y: shape[11] },
				]);
				return;
			}
		}

		if (radius === 0) {
			this.context.rect(x, y, width, height);
		} else {
			this.context.roundRect(x, y, width, height, radius);
		}
	}

	/**
	 * 図形を 1 色で塗る。
	 *
	 * @param {Float32Array} shape 図形
	 * @param {number} color 色
	 */
	fill(shape, color) {
		this.context.beginPath();
		this.addShape(shape);
		this.context.fillStyle = this.color(color);
		this.context.fill();
	}

	/**
	 * 続く図形を 1 色で塗るようにする。
	 *
	 * @param {number} color 色
	 */
	useColor(color) {
		this.brush = { style: this.color(color), matrix: null };
	}

	/**
	 * 続く図形をグラデーションで塗るようにする。
	 *
	 * @param {boolean} isRadial 円形なら真、線形なら偽
	 * @param {Float32Array} place 線形なら始点と終点、円形なら中心と横と縦の半径
	 * @param {Float32Array} offsets 色の位置
	 * @param {Uint32Array} colors 色
	 */
	useGradient(isRadial, place, offsets, colors) {
		const { context } = this;
		const [x, y, a, b] = place;
		const gradient = isRadial ? context.createRadialGradient(0, 0, 0, 0, 0, 1) : context.createLinearGradient(x, y, a, b);

		offsets.forEach((offset, index) => {
			gradient.addColorStop(Math.min(Math.max(offset, 0), 1), this.color(colors[index]));
		});
		// 半径 1 の円を、楕円の位置と大きさに合わせる。
		this.brush = { style: gradient, matrix: isRadial ? [a, 0, 0, b, x, y] : null };
	}

	/**
	 * 続く図形を、中心のまわりを 1 周するグラデーションで塗るようにする。
	 *
	 * @param {number} x 中心の横の位置
	 * @param {number} y 中心の縦の位置
	 * @param {number} angle 始まりの角度。右向きを 0 とする時計回りのラジアン
	 * @param {Float32Array} offsets 色の位置
	 * @param {Uint32Array} colors 色
	 */
	useConic(x, y, angle, offsets, colors) {
		const { context } = this;

		// 古いブラウザにはないので、最初の色だけで塗る。
		if (!context.createConicGradient) {
			this.useColor(colors[0]);
			return;
		}

		const gradient = context.createConicGradient(angle, x, y);

		offsets.forEach((offset, index) => {
			gradient.addColorStop(Math.min(Math.max(offset, 0), 1), this.color(colors[index]));
		});
		this.brush = { style: gradient, matrix: null };
	}

	/**
	 * 今のパスの内側を、選んだ塗り方で塗る。
	 *
	 * @param {CanvasFillRule} rule 重なる部分の塗り方
	 */
	fillWithBrush(rule) {
		const { context, brush } = this;

		context.fillStyle = brush.style;

		if (!brush.matrix) {
			context.fill(rule);
			return;
		}

		// パスの座標は決まっているので、ここでの変形は塗り方だけに効く。
		context.save();
		context.transform(...brush.matrix);
		context.fill(rule);
		context.restore();
	}

	/**
	 * 図形を、選んだ塗り方で塗る。
	 *
	 * @param {Float32Array} shape 図形
	 */
	fillShape(shape) {
		this.context.beginPath();
		this.addShape(shape);
		this.fillWithBrush("nonzero");
	}

	/**
	 * パスの内側を、選んだ塗り方で塗る。
	 *
	 * @param {Float32Array} path 種類の番号と座標の並び
	 * @param {CanvasFillRule} rule 重なる部分の塗り方
	 */
	fillPath(path, rule) {
		this.context.beginPath();
		this.addPath(path);
		this.fillWithBrush(rule);
	}

	/**
	 * パスに沿って、選んだ塗り方で線を引く。
	 *
	 * @param {Float32Array} path 種類の番号と座標の並び
	 * @param {Float32Array} options 太さ、miter の上限、破線のずれ、端の形、角の形
	 * @param {Float32Array} dash 線と隙間の長さの繰り返し
	 */
	strokePath(path, options, dash) {
		const { brush } = this;
		const { matrix } = brush;

		// 変形すると線の太さも変わるので、別の描画対象に線を引いてから、その部分だけに色を付ける。
		if (matrix) {
			this.pushOpacity(1);
		}

		const { context } = this;
		const [width, miterLimit, dashOffset, cap, join] = options;

		context.lineWidth = width;
		context.miterLimit = miterLimit;
		context.lineDashOffset = dashOffset;
		context.lineCap = CAPS[cap];
		context.lineJoin = JOINS[join];
		context.setLineDash([...dash]);
		context.beginPath();
		this.addPath(path);
		context.strokeStyle = matrix ? "#000" : brush.style;
		context.stroke();

		if (matrix) {
			this.tint(brush.style, matrix);
			this.popOpacity();
		}
	}

	/**
	 * 今の描画対象の、すでに描いた部分だけに色を付ける。
	 *
	 * @param {string | CanvasGradient} style 色
	 * @param {[number, number, number, number, number, number]} matrix 色に掛ける変形
	 */
	tint(style, matrix) {
		const { context } = this;
		const outer = context.getTransform();

		context.save();
		context.globalCompositeOperation = "source-in";
		context.setTransform(1, 0, 0, 1, 0, 0);
		context.beginPath();
		context.rect(0, 0, context.canvas.width, context.canvas.height);
		context.setTransform(outer);
		context.transform(...matrix);
		context.fillStyle = style;
		context.fill();
		context.restore();
	}

	/**
	 * 直線と曲線の並びを今のパスに加える。番号は src/wasm/renderer.rs の `encode_path` と一致させること。
	 *
	 * @param {Float32Array} path 種類の番号と座標の並び
	 */
	addPath(path) {
		const { context } = this;
		let index = 0;
		const next = () => path[index++];

		while (index < path.length) {
			switch (next()) {
				case 0:
					context.moveTo(next(), next());
					break;
				case 1:
					context.lineTo(next(), next());
					break;
				case 2:
					context.quadraticCurveTo(next(), next(), next(), next());
					break;
				case 3:
					context.bezierCurveTo(next(), next(), next(), next(), next(), next());
					break;
				default:
					context.closePath();
			}
		}
	}

	/**
	 * 2 つの図形の間を塗る。
	 *
	 * @param {Float32Array} outer 外側
	 * @param {Float32Array} inner 内側
	 * @param {number} color 色
	 */
	ring(outer, inner, color) {
		this.context.beginPath();
		this.addShape(outer);
		this.addShape(inner);
		this.context.fillStyle = this.color(color);
		this.context.fill("evenodd");
	}

	/**
	 * 四角形を塗る。
	 *
	 * @param {Float32Array} points 4 点の座標
	 * @param {number} color 色
	 */
	quad(points, color) {
		const { context } = this;

		context.beginPath();
		context.moveTo(points[0], points[1]);
		context.lineTo(points[2], points[3]);
		context.lineTo(points[4], points[5]);
		context.lineTo(points[6], points[7]);
		context.closePath();
		context.fillStyle = this.color(color);
		context.fill();
	}

	/**
	 * 影だけを描く。図形本体は描画面の外に置き、影を本来の位置へずらす。
	 *
	 * @param {Float32Array} shape 影の形
	 * @param {number} blur CSS のぼかし
	 * @param {number} color 色
	 * @param {Float32Array | null} cutout 描かない部分
	 */
	shadow(shape, blur, color, cutout) {
		const { context } = this;
		const { canvas } = context;

		context.save();

		if (cutout) {
			this.clipOutside(cutout);
		}

		const matrix = context.getTransform();
		const scale = widestScale(matrix);
		const spread = blur * 2;
		const width = Math.ceil((Math.abs(shape[2]) + spread * 2) * scale);
		const height = Math.ceil((Math.abs(shape[3]) + spread * 2) * scale);

		// Canvas の影は円くしかぼけない。縦横で倍率が違えば、変形する前の形で描いてから伸ばす。
		if (blur > 0 && !isEven(matrix) && Math.max(width, height) <= MAX_LAYER) {
			const left = Math.min(shape[0], shape[0] + shape[2]) - spread;
			const top = Math.min(shape[1], shape[1] + shape[3]) - spread;
			const layer = this.createLayer(Math.max(width, 1), Math.max(height, 1));

			layer.setTransform(scale, 0, 0, scale, -left * scale, -top * scale);
			this.context = layer;
			this.shadow(shape, blur, color, null);
			this.context = context;
			context.drawImage(layer.canvas, left, top, layer.canvas.width / scale, layer.canvas.height / scale);
			context.restore();
			return;
		}

		// 回転や拡大のかかった図形も確実に外へ出る距離。
		const reach = (Math.abs(shape[2]) + Math.abs(shape[3]) + blur * 2) * matrixScale(matrix);
		const distance = Math.ceil(canvas.width + Math.abs(matrix.e) + reach * 2);

		context.shadowBlur = blur * matrixScale(matrix);
		context.shadowColor = this.color(color);
		context.shadowOffsetX = distance;
		matrix.e -= distance;
		context.setTransform(matrix);
		context.beginPath();
		this.addShape(shape);
		// 影の濃さは図形の不透明度にも比例するため、不透明で塗る。
		context.fillStyle = "#000";
		context.fill();
		context.restore();
	}

	/**
	 * 図形の外側だけを描けるようにする。
	 *
	 * @param {Float32Array} shape 除く部分
	 */
	clipOutside(shape) {
		const { context } = this;
		const matrix = context.getTransform();

		context.beginPath();
		this.addShape(shape);
		context.setTransform(1, 0, 0, 1, 0, 0);
		context.rect(0, 0, context.canvas.width, context.canvas.height);
		context.clip("evenodd");
		context.setTransform(matrix);
	}

	/**
	 * 1 行の文字を描く。
	 *
	 * @param {string} text 文字列
	 * @param {string} font CSS の font
	 * @param {number} x 基線の左端
	 * @param {number} y 基線
	 * @param {number} color 色
	 * @param {number} letterSpacing 字間
	 */
	text(text, font, x, y, color, letterSpacing) {
		const { context } = this;

		context.font = font;
		context.letterSpacing = `${letterSpacing}px`;
		context.fillStyle = this.color(color);
		context.fillText(text, x, y);
	}

	/**
	 * 画像を描く。
	 *
	 * @param {CanvasImageSource} image 画像
	 * @param {Float32Array} rect 合わせる矩形
	 * @param {Float32Array} clip 描く範囲
	 */
	image(image, rect, clip) {
		const { context } = this;

		context.save();
		context.beginPath();
		this.addShape(clip);
		context.clip();
		context.drawImage(image, rect[0], rect[1], rect[2], rect[3]);
		context.restore();
	}

	/**
	 * 描く範囲を図形の内側に限る。`pop` で戻す。
	 *
	 * @param {Float32Array} shape 範囲
	 */
	pushClip(shape) {
		this.clips.push(clipBounds(shape, this.context.getTransform(), this.clips.at(-1)));
		this.context.save();
		this.context.beginPath();
		this.addShape(shape);
		this.context.clip();
	}

	/**
	 * 描く範囲をパスの内側に狭める。`pop` で戻す。
	 *
	 * @param {Float32Array} path 種類の番号と座標の並び
	 * @param {CanvasFillRule} [rule] 重なる部分の扱い
	 */
	pushClipPath(path, rule = "nonzero") {
		// 範囲は、外側の切り抜きのまま広めに見積もる。背景の輪郭は、直前に開いた四角形に収まる。
		this.clips.push(this.clips.at(-1) ?? null);
		this.context.save();
		this.context.beginPath();
		this.addPath(path);
		this.context.clip(rule);
	}

	/**
	 * 変形を重ねる。`pop` で戻す。
	 *
	 * @param {Float32Array} matrix CSS の matrix() と同じ並び
	 */
	pushTransform(matrix) {
		const [a, b, c, d, e, f] = matrix;

		this.clips.push(this.clips.at(-1) ?? null);
		this.context.save();
		this.context.transform(a, b, c, d, e, f);
	}

	/**
	 * 奥行きのある平面の中身を、平らなまま別の描画対象に描き始める。`popProjection` で写す。
	 *
	 * @param {Float32Array} matrix 描画対象の画素から外側の座標への、3行3列の射影変換
	 * @param {Float32Array} place 中身の座標から描画対象の画素への変形
	 * @param {number} width 幅
	 * @param {number} height 高さ
	 */
	pushProjection(matrix, place, width, height) {
		const layer = this.createLayer(width, height);

		const [a, b, c, d, e, f] = place;

		layer.setTransform(a, b, c, d, e, f);
		this.parents.push(this.context);
		this.clips.push(null);
		this.projections.push(matrix);
		this.context = layer;
	}

	/** 平面の中身を描き終え、奥行きを付けて外側に重ねる。 */
	popProjection() {
		const parent = this.parents.pop();
		const matrix = this.projections.pop();

		if (!parent || !matrix) {
			return;
		}

		const layer = this.context;
		const { canvas } = parent;

		this.clips.pop();
		this.context = parent;
		parent.save();

		const whole = projected(parent.getTransform(), matrix);

		this.projector ??= new Projector();
		parent.setTransform(1, 0, 0, 1, 0, 0);

		const picture = this.projector.draw(layer.canvas, whole, canvas.width, canvas.height);

		if (picture) {
			parent.drawImage(picture, 0, 0, canvas.width, canvas.height, 0, 0, canvas.width, canvas.height);
		} else {
			// WebGL が使えなければ、中央での見え方に合わせた、遠近のない変形で描く。
			parent.setTransform(...flattened(whole, layer.canvas.width / 2, layer.canvas.height / 2));
			parent.drawImage(layer.canvas, 0, 0);
		}

		parent.restore();
	}

	/** 直前のクリップまたは変形を取り消す。 */
	pop() {
		this.clips.pop();
		this.context.restore();
	}

	/**
	 * 以降の描画を別の描画対象にまとめる。`popOpacity` で重ねる。
	 *
	 * @param {number} opacity 不透明度
	 * @param {number} margin 外側の描画対象より四方へ広げる画素の数
	 */
	pushOpacity(opacity, margin = 0) {
		const parent = this.context;

		// 重ねるときの濃さは、外側の描画対象の状態として覚えさせる。
		parent.save();
		parent.globalAlpha = opacity;
		const width = parent.canvas.width + margin * 2;
		const height = parent.canvas.height + margin * 2;
		const reused = this.isScreenSize(width, height) ? this.layers.pop() : undefined;
		const layer = reused ?? this.createLayer(width, height);

		layer.save();
		layer.setTransform(1, 0, 0, 1, 0, 0);
		layer.clearRect(0, 0, layer.canvas.width, layer.canvas.height);

		const matrix = parent.getTransform();

		matrix.e += margin;
		matrix.f += margin;
		layer.setTransform(matrix);
		this.parents.push(parent);
		// 外側の切り抜きは、描いた面を親に重ねるときだけ効く。
		this.clips.push(null);
		this.context = layer;
	}

	/**
	 * まとめた描画を外側に重ねる。外側のクリップはここで効く。
	 *
	 * @param {number} margin `pushOpacity` に渡した値
	 */
	popOpacity(margin = 0) {
		const parent = this.parents.pop();

		if (!parent) {
			return;
		}

		const layer = this.context;

		parent.setTransform(1, 0, 0, 1, 0, 0);
		parent.drawImage(layer.canvas, -margin, -margin);
		parent.restore();
		layer.restore();

		const { width, height } = layer.canvas;
		const count = this.layers.length + 1;

		if (this.isScreenSize(width, height) && count <= MAX_CACHED_LAYERS &&
			count * width * height <= MAX_CACHED_PIXELS) {
			this.layers.push(layer);
		} else {
			layer.canvas.width = 1;
			layer.canvas.height = 1;
		}

		this.clips.pop();
		this.context = parent;
	}

	/** `pushOpacity(1)` でまとめた描画に掛けるマスクを描き始める。`popOpacity` で、描いた部分だけを残す。 */
	beginMask() {
		this.pushOpacity(1);

		const content = this.parents.at(-1);

		// 重ねた後に、`popOpacity` が元の状態に戻す。
		if (content) {
			content.globalCompositeOperation = "destination-in";
		}
	}

	/**
	 * 効果をかける描画をまとめ始める。`popFilter` で重ねる。
	 *
	 * 影やぼかしは画面の外の中身からも届くので、その分だけ広い描画対象に描く。
	 *
	 * @param {Float32Array} filters 効果の並び
	 */
	pushFilter(filters) {
		const margin = Math.min(filterReach(filters, this.context.getTransform()), MAX_MARGIN);

		this.filters.push({ filters, margin });
		this.pushOpacity(1, margin);
	}

	/** まとめた描画に効果をかけて、外側に重ねる。 */
	popFilter() {
		const group = this.filters.pop();

		if (group) {
			this.filterContext(this.context, group.filters);
		}

		this.popOpacity(group?.margin);
	}

	/**
	 * ここまでに描いた内容に効果をかける。今のクリップの中だけが変わる。
	 *
	 * @param {Float32Array} filters 効果の並び
	 */
	backdrop(filters) {
		const { context } = this;
		const { canvas } = context;
		const clip = this.clips.at(-1);

		// 同じ画素内で離れている切り抜きを、丸めてから交差と見なさない。
		if (!filters.length || (clip && !(clip.left < clip.right && clip.top < clip.bottom))) {
			return;
		}

		const left = Math.max(0, Math.floor(clip?.left ?? 0));
		const top = Math.max(0, Math.floor(clip?.top ?? 0));
		const right = Math.min(canvas.width, Math.ceil(clip?.right ?? canvas.width));
		const bottom = Math.min(canvas.height, Math.ceil(clip?.bottom ?? canvas.height));

		if (!(left < right && top < bottom)) {
			return;
		}

		// ぼかしや影が参照する周囲だけを足し、最終的な書き戻しは切り抜きの中に限る。
		const matrix = context.getTransform();
		const margin = Math.min(filterReach(filters, matrix), MAX_MARGIN);
		const x = Math.max(left - margin, 0);
		const y = Math.max(top - margin, 0);
		const width = Math.min(right + margin, canvas.width) - x;
		const height = Math.min(bottom + margin, canvas.height) - y;
		const copy = this.createLayer(width, height);
		let start = 0;

		// 最初のぼかしや影は背景を写すときにかけ、複製用の面をもう1枚作らずに済ませる。
		copy.save();

		if (isEven(matrix) && filters[0] !== 2) {
			const effect = canvasFilter(filters, 0, matrix);

			copy.filter = effect.css;
			start = effect.next;
		}

		copy.drawImage(canvas, x, y, width, height, 0, 0, width, height);
		copy.restore();

		if (start < filters.length) {
			copy.setTransform(matrix);
			this.filterContext(copy, filters.subarray(start), {
				left: left - x, top: top - y, right: right - x, bottom: bottom - y,
			});
		}

		context.save();
		context.setTransform(1, 0, 0, 1, 0, 0);
		context.globalCompositeOperation = "copy";
		context.drawImage(copy.canvas, x, y);
		context.restore();
	}

	/**
	 * 描画対象の中身に、並んだ順に効果をかける。長さは今の拡大率に合わせる。
	 *
	 * @param {Context} target 効果をかける描画対象
	 * @param {Float32Array} filters 効果の並び
	 * @param {Bounds} [region] 最後の色変換が必要な部分
	 */
	filterContext(target, filters, region) {
		// 色だけを変更するなら、縦横で倍率が違っていても画素を伸び縮みさせない。
		if (filters.length === 21 && filters[0] === 2) {
			colorMatrix(target, filters.subarray(1), region);
			return;
		}

		const { width, height } = target.canvas;
		const transform = target.getTransform();
		const scale = widestScale(transform);
		const flat = isEven(transform) ? null : this.flatten(transform, scale, width, height);

		// Canvas の効果は円くしかぼけない。縦横で倍率が違えば、変形する前の形に戻してかける。
		if (flat) {
			flat.context.drawImage(target.canvas, 0, 0);
			flat.context.setTransform(scale, 0, 0, scale, 0, 0);
			this.filterContext(flat.context, filters);
			target.save();
			target.setTransform(1, 0, 0, 1, 0, 0);
			target.clearRect(0, 0, width, height);
			target.setTransform(flat.back);
			target.drawImage(flat.context.canvas, 0, 0);
			target.restore();
			return;
		}

		for (let index = 0; index < filters.length; ) {
			const kind = filters[index];

			if (kind === 2) {
				// 後続のぼかしや影は周囲も読む。最後の色変換に限り余白の読み戻しを省く。
				const last = index + 21 === filters.length;

				colorMatrix(target, filters.subarray(index + 1, index + 21), last ? region : undefined);
				index += 21;
				continue;
			}

			const source = this.createLayer(width, height);

			source.drawImage(target.canvas, 0, 0);
			target.save();
			target.setTransform(1, 0, 0, 1, 0, 0);
			target.clearRect(0, 0, width, height);

			const effect = canvasFilter(filters, index, transform);

			target.filter = effect.css;
			index = effect.next;
			target.drawImage(source.canvas, 0, 0);
			target.restore();
		}
	}

	/**
	 * 描画対象の全体を、伸び縮みとゆがみを除いた形で写せる描画対象を作る。
	 *
	 * @param {DOMMatrix} matrix 除く変形
	 * @param {number} scale 除いた後の拡大率
	 * @param {number} width 写す描画対象の幅
	 * @param {number} height 写す描画対象の高さ
	 * @returns {{ context: Context, back: DOMMatrix } | null} 写す変形を設定した描画対象と、元の形に戻す変形。大きすぎれば null
	 */
	flatten(matrix, scale, width, height) {
		const back = new DOMMatrix([matrix.a / scale, matrix.b / scale, matrix.c / scale, matrix.d / scale, 0, 0]);
		const into = back.inverse();
		const corners = [[0, 0], [width, 0], [0, height], [width, height]]
			.map(([x, y]) => mapOffset(into, x, y));
		const left = Math.min(...corners.map(([x]) => x));
		const top = Math.min(...corners.map(([, y]) => y));
		const across = Math.ceil(Math.max(...corners.map(([x]) => x)) - left);
		const down = Math.ceil(Math.max(...corners.map(([, y]) => y)) - top);

		// つぶれた変形は戻せず、数にならない。
		if (!(Math.max(across, down) <= MAX_LAYER)) {
			return null;
		}

		const context = this.createLayer(Math.max(across, 1), Math.max(down, 1));

		context.setTransform(into.a, into.b, into.c, into.d, -left, -top);
		return { context, back: back.translate(left, top) };
	}

	/**
	 * 描画面と同じ大きさかを返す。中間の描画対象は、この大きさのものだけを使い回す。
	 *
	 * @param {number} width 幅
	 * @param {number} height 高さ
	 * @returns {boolean} 同じなら真
	 */
	isScreenSize(width, height) {
		return width === this.canvas.width && height === this.canvas.height;
	}

	/**
	 * 中間の描画対象を作る。
	 *
	 * @param {number} width 幅
	 * @param {number} height 高さ
	 * @returns {Context} 描画対象
	 */
	createLayer(width, height) {
		const canvas = document.createElement("canvas");

		canvas.width = width;
		canvas.height = height;
		return createContext(canvas, true);
	}
}

/**
 * Canvas 2D の描画対象を得る。
 *
 * @param {HTMLCanvasElement} canvas 対象
 * @param {boolean} alpha 透明な部分を持つか
 * @returns {Context} 描画対象
 */
function createContext(canvas, alpha) {
	const context = canvas.getContext("2d", { alpha });

	if (!context) {
		throw new Error((navigator.language.startsWith("ja") ? "このブラウザでは Canvas 2D を使えません" : "Canvas 2D is not available in this browser"));
	}

	return context;
}

/**
 * 変形の平均の拡大率を求める。
 *
 * @param {DOMMatrix} matrix 変形
 * @returns {number} 拡大率
 */
function matrixScale(matrix) {
	return Math.sqrt(Math.abs(matrix.a * matrix.d - matrix.b * matrix.c));
}
