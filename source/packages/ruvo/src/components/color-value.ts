// 色の文字 (`#rrggbb`、`#rrggbbaa`) と、色相、彩度、明度の変換。

/** 色相は 0 から 360、ほかは 0 から 100。 */
export type Hsl = { hue: number; saturation: number; lightness: number; alpha: number };

/** `#rrggbb` か `#rrggbbaa` を、小文字の8桁にする。読めなければ undefined。 */
export function hexColor(text: string): string | undefined {
	const found = /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(text.trim());

	return found ? `#${found[1]}${found[2] ?? "ff"}`.toLowerCase() : undefined;
}

/** 8桁の色を HSL にする。 */
export function toHsl(color: string): Hsl {
	const [red, green, blue, alpha] = [1, 3, 5, 7].map((at) =>
		Number.parseInt(color.slice(at, at + 2), 16) / 255) as [number, number, number, number];
	const high = Math.max(red, green, blue);
	const low = Math.min(red, green, blue);
	const lightness = (high + low) / 2;
	const chroma = high - low;
	let hue = 0;

	if (chroma > 0) {
		if (high === red) {
			hue = ((green - blue) / chroma + 6) % 6;
		} else if (high === green) {
			hue = (blue - red) / chroma + 2;
		} else {
			hue = (red - green) / chroma + 4;
		}
	}

	return {
		hue: Math.round(hue * 60),
		saturation: chroma === 0 ? 0 : Math.round((chroma / (1 - Math.abs(2 * lightness - 1))) * 100),
		lightness: Math.round(lightness * 100),
		alpha: Math.round(alpha * 100),
	};
}

/** HSL を8桁の色にする。 */
export function fromHsl({ hue, saturation, lightness, alpha }: Hsl): string {
	const light = lightness / 100;
	const spread = (saturation / 100) * Math.min(light, 1 - light);
	const channel = (offset: number): number => {
		const at = (offset + hue / 30) % 12;

		return light - spread * Math.max(-1, Math.min(at - 3, 9 - at, 1));
	};
	const bytes = [channel(0), channel(8), channel(4), alpha / 100].map((value) =>
		Math.round(value * 255).toString(16).padStart(2, "0"));

	return `#${bytes.join("")}`;
}
