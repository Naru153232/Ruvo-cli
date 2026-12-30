/**
 * Canvas 2D の通常の効果と背景の効果で、変形後の範囲、ぼかしの倍率、色の計算を共有する。
 * @typedef {CanvasRenderingContext2D} Context
 * @typedef {{ left: number, top: number, right: number, bottom: number }} Bounds 物理画素の範囲。
 */

/**
 * 四角形の四隅を変形し、既に開いている切り抜きと重なる範囲を返す。
 * 角丸とパスの正確な切り抜きは Canvas 側が行う。
 *
 * @param {Float32Array} shape 角丸の四角形
 * @param {DOMMatrix} matrix 開いたときの変形
 * @param {Bounds | null | undefined} outer 外側の切り抜き
 * @returns {Bounds}
 */
export function clipBounds(shape, matrix, outer) {
	const [x, y, width, height] = shape;
	const { a, b, c, d, e, f } = matrix;

	if (!width || !height || a * d === b * c) {
		return { left: 0, top: 0, right: 0, bottom: 0 };
	}

	const startX = a * x + c * y + e;
	const startY = b * x + d * y + f;
	const left = startX + Math.min(0, a * width) + Math.min(0, c * height);
	const top = startY + Math.min(0, b * width) + Math.min(0, d * height);
	const right = startX + Math.max(0, a * width) + Math.max(0, c * height);
	const bottom = startY + Math.max(0, b * width) + Math.max(0, d * height);

	if (!outer) {
		return { left, top, right, bottom };
	}

	return {
		left: Math.max(left, outer.left),
		top: Math.max(top, outer.top),
		right: Math.min(right, outer.right),
		bottom: Math.min(bottom, outer.bottom),
	};
}

/**
 * 色を一色に置き換え、透け具合を定数倍するだけの行列かを返す。
 *
 * @param {Float32Array} m 4行5列の行列
 * @returns {boolean}
 */
function isTint(m) {
	return m.every((value, at) => value === 0 || at === 4 || at === 9 || at === 14 || at === 18)
		&& m[18] >= 0 && m[18] <= 1;
}

/**
 * 色の行列を指定範囲の画素にかける。
 *
 * @param {Context} target 描画対象
 * @param {Float32Array} m 4行5列の行列
 * @param {Bounds} [region] 最後の色変換に必要な部分。未指定なら全面
 */
export function colorMatrix(target, m, region) {
	// 単色の塗り替えは合成で行う。別のサーバーの画像を描いた面は、画素を読めない。
	if (isTint(m)) {
		target.save();
		target.setTransform(1, 0, 0, 1, 0, 0);
		target.globalCompositeOperation = "source-in";
		target.fillStyle = `rgba(${m[4] * 255}, ${m[9] * 255}, ${m[14] * 255}, ${m[18]})`;
		target.fillRect(0, 0, target.canvas.width, target.canvas.height);
		target.restore();
		return;
	}

	const left = region?.left ?? 0;
	const top = region?.top ?? 0;
	const width = (region?.right ?? target.canvas.width) - left;
	const height = (region?.bottom ?? target.canvas.height) - top;
	let image;

	try {
		image = target.getImageData(left, top, width, height);
	} catch (error) {
		// 画素を読めないときは効果を掛けずに表示し、アプリは止めない。
		if (!(error instanceof DOMException) || error.name !== "SecurityError") {
			throw error;
		}

		return;
	}

	const data = image.data;

	for (let at = 0; at < data.length; at += 4) {
		const [r, g, b, a] = [data[at], data[at + 1], data[at + 2], data[at + 3]];

		for (let row = 0; row < 4; row++) {
			const k = row * 5;

			data[at + row] = m[k] * r + m[k + 1] * g + m[k + 2] * b + m[k + 3] * a + m[k + 4] * 255;
		}
	}

	target.putImageData(image, left, top);
}

/**
 * 変形から平行移動を除き、影のずれや面の端までの距離を画素の単位に直す。
 *
 * @param {DOMMatrix} matrix 変形
 * @param {number} x 横のずれ
 * @param {number} y 縦のずれ
 * @returns {[number, number]} 画素での横と縦のずれ
 */
export function mapOffset(matrix, x, y) {
	return [matrix.a * x + matrix.c * y, matrix.b * x + matrix.d * y];
}

/**
 * 通常の効果と背景の効果で、同じ変形からぼかしの半径と影の向きを求める。
 *
 * @param {Float32Array} filters 効果の並び
 * @param {number} index ぼかしまたは影の開始位置
 * @param {DOMMatrix} matrix 描画時の変形
 * @returns {{ css: string, next: number }} Canvas の指定と次の効果の位置
 */
export function canvasFilter(filters, index, matrix) {
	const scale = widestScale(matrix);

	if (filters[index] === 0) {
		return { css: `blur(${filters[index + 1] * scale}px)`, next: index + 2 };
	}

	const [x, y, blur, r, g, b, a] = filters.subarray(index + 1, index + 8);
	const [across, down] = mapOffset(matrix, x, y);
	const color = `rgba(${r}, ${g}, ${b}, ${a / 255})`;

	return {
		css: `drop-shadow(${across}px ${down}px ${blur * scale}px ${color})`,
		next: index + 8,
	};
}

/**
 * 効果が中身の外へ届く画素の数を求める。
 *
 * @param {Float32Array} filters 効果の並び
 * @param {DOMMatrix} matrix 変形
 * @returns {number} 画素の数
 */
export function filterReach(filters, matrix) {
	const scale = widestScale(matrix);
	let reach = 0;

	for (let index = 0; index < filters.length; ) {
		switch (filters[index]) {
			case 0:
				reach += filters[index + 1] * scale * 3;
				index += 2;
				break;
			case 1: {
				const [across, down] = mapOffset(matrix, filters[index + 1], filters[index + 2]);

				reach += filters[index + 3] * scale * 3 + Math.max(Math.abs(across), Math.abs(down));
				index += 8;
				break;
			}
			default:
				index += 21;
		}
	}

	return Math.ceil(reach);
}

/**
 * 変形の、横と縦のうち広い方の拡大率を求める。
 *
 * @param {DOMMatrix} matrix 変形
 * @returns {number} 拡大率
 */
export function widestScale(matrix) {
	return Math.max(Math.hypot(matrix.a, matrix.c), Math.hypot(matrix.b, matrix.d));
}

/**
 * 変形がどの向きにも同じ倍率かを返す。
 *
 * @param {DOMMatrix} matrix 変形
 * @returns {boolean} 移動、回転、反転、同じ倍率の拡大だけなら真
 */
export function isEven(matrix) {
	const across = matrix.a * matrix.a + matrix.c * matrix.c;
	const down = matrix.b * matrix.b + matrix.d * matrix.d;
	const both = matrix.a * matrix.b + matrix.c * matrix.d;
	const allowed = Math.max(across, down) * 0.001;

	return Math.abs(across - down) <= allowed && Math.abs(both) <= allowed;
}
