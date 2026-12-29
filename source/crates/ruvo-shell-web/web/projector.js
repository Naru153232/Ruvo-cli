/**
 * 平らな画像を、奥行きのある平面として写す。
 *
 * Canvas 2D の変形は遠近を表せないので、WebGL で1枚の四角形に貼って写す。
 */

/** 四角形の4つの角を、画像の割合で並べたもの。 */
const CORNERS = new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]);

/** 角を射影変換で移す。割り算と、視点より手前の切り取りは WebGL が行う。 */
const VERTEX = `#version 300 es
in vec2 corner;
uniform mat3 matrix;
uniform vec2 size;
uniform vec2 screen;
out vec2 at;

void main() {
	vec3 place = matrix * vec3(corner * size, 1.0);

	at = corner;
	gl_Position = vec4(
		place.x / screen.x * 2.0 - place.z,
		place.z - place.y / screen.y * 2.0,
		0.0,
		place.z
	);
}`;

/** 画像の色をそのまま塗る。 */
const FRAGMENT = `#version 300 es
precision highp float;
in vec2 at;
uniform sampler2D picture;
out vec4 color;

void main() {
	color = texture(picture, at);
}`;

/**
 * 変形の内側に、射影変換を重ねる。
 *
 * @param {DOMMatrix} outer 外側の変形
 * @param {Float32Array} inner 行ごとに並べた、3行3列の射影変換
 * @returns {number[]} 行ごとに並べた射影変換
 */
export function projected(outer, inner) {
	const rows = [[outer.a, outer.c, outer.e], [outer.b, outer.d, outer.f], [0, 0, 1]];

	return rows.flatMap((row) => [0, 1, 2].map((column) => {
		return row[0] * inner[column] + row[1] * inner[column + 3] + row[2] * inner[column + 6];
	}));
}

/**
 * 射影変換を、点 `(x, y)` のまわりでの見え方が同じになる、遠近のない変形にする。
 *
 * @param {number[]} matrix 行ごとに並べた射影変換
 * @param {number} x 横の位置
 * @param {number} y 縦の位置
 * @returns {[number, number, number, number, number, number]} CSS の matrix() と同じ並び
 */
export function flattened(matrix, x, y) {
	/** @param {number} at 射影変換の行の先頭 */
	const row = (at) => matrix[at] * x + matrix[at + 1] * y + matrix[at + 2];
	const depth = row(6);
	const [left, top] = [row(0) / depth, row(3) / depth];
	/**
	 * 各軸の傾きを求める。
	 * @param {number} at 行の先頭
	 * @param {number} place 射影後の座標
	 * @param {number} axis 横は 0、縦は 1
	 */
	const slope = (at, place, axis) => (matrix[at + axis] - place * matrix[6 + axis]) / depth;
	const [a, b, c, d] = [slope(0, left, 0), slope(3, top, 0), slope(0, left, 1), slope(3, top, 1)];

	return [a, b, c, d, left - a * x - c * y, top - b * x - d * y];
}

/** 画像を平面として写す、WebGL の描画対象。 */
export class Projector {
	/** 描画対象を作る。 */
	constructor() {
		this.canvas = document.createElement("canvas");
		/** @type {ReturnType<typeof prepare>} 写す準備。WebGL が使えなければ null。 */
		this.ready = prepare(this.canvas);
	}

	/**
	 * 画像を写す。結果は、次に呼ぶまで使える。
	 *
	 * @param {HTMLCanvasElement} picture 写す画像
	 * @param {number[]} matrix 画像の画素から描画対象の画素への、行ごとに並べた射影変換
	 * @param {number} width 描画対象の幅
	 * @param {number} height 描画対象の高さ
	 * @returns {HTMLCanvasElement | null} 写した画像。左上から `width`×`height` を使う。写せなければ null
	 */
	draw(picture, matrix, width, height) {
		// 描画の途中で失われた文脈は、作り直す。
		if (this.ready?.gl.isContextLost()) {
			this.canvas = document.createElement("canvas");
			this.ready = prepare(this.canvas);
		}

		if (!this.ready) {
			return null;
		}

		const { gl, places } = this.ready;

		if (this.canvas.width !== width || this.canvas.height !== height) {
			this.canvas.width = width;
			this.canvas.height = height;
		}

		try {
			gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, picture);
		} catch (error) {
			// 別のサーバーの画像を描いた面は、WebGL に渡せない。
			if (!(error instanceof DOMException) || error.name !== "SecurityError") {
				throw error;
			}

			return null;
		}

		gl.generateMipmap(gl.TEXTURE_2D);
		gl.viewport(0, 0, width, height);
		gl.clear(gl.COLOR_BUFFER_BIT);
		gl.uniformMatrix3fv(places.matrix, true, matrix);
		gl.uniform2f(places.size, picture.width, picture.height);
		gl.uniform2f(places.screen, width, height);
		gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
		return this.canvas;
	}
}

/**
 * 写すためのプログラムと画像の置き場所を用意する。
 *
 * @param {HTMLCanvasElement} canvas 描画対象
 * @returns {{ gl: WebGL2RenderingContext, places: Record<"matrix" | "size" | "screen", WebGLUniformLocation | null> } | null} 使えなければ null
 */
function prepare(canvas) {
	const gl = canvas.getContext("webgl2", { antialias: false, depth: false, premultipliedAlpha: true });

	if (!gl) {
		return null;
	}

	const program = gl.createProgram();

	if (!program) {
		return null;
	}

	/** @type {[number, string][]} 頂点と画素の処理。 */
	const stages = [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]];

	for (const [kind, source] of stages) {
		const shader = gl.createShader(kind);

		if (!shader) {
			gl.deleteProgram(program);
			return null;
		}

		gl.shaderSource(shader, source);
		gl.compileShader(shader);
		gl.attachShader(program, shader);
		// プログラムが参照している間だけ残し、初期化の途中で失敗したときも解放する。
		gl.deleteShader(shader);
	}

	gl.linkProgram(program);

	if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
		gl.deleteProgram(program);
		return null;
	}

	const buffer = gl.createBuffer();
	const texture = gl.createTexture();

	if (!buffer || !texture) {
		gl.deleteTexture(texture);
		gl.deleteBuffer(buffer);
		gl.deleteProgram(program);
		return null;
	}

	gl.useProgram(program);
	gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
	gl.bufferData(gl.ARRAY_BUFFER, CORNERS, gl.STATIC_DRAW);

	const corner = gl.getAttribLocation(program, "corner");

	gl.enableVertexAttribArray(corner);
	gl.vertexAttribPointer(corner, 2, gl.FLOAT, false, 0, 0);
	gl.bindTexture(gl.TEXTURE_2D, texture);
	gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
	gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
	gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
	gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);

	// 傾いた面の、遠い側のぼやけを減らす。
	const fine = gl.getExtension("EXT_texture_filter_anisotropic");

	if (fine) {
		gl.texParameterf(gl.TEXTURE_2D, fine.TEXTURE_MAX_ANISOTROPY_EXT, 4);
	}

	const [matrix, size, screen] = ["matrix", "size", "screen"].map((name) => gl.getUniformLocation(program, name));

	return { gl, places: { matrix, size, screen } };
}
