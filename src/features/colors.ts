export type Rgb = [number, number, number];

export const WHITE: Rgb = [255, 255, 255];
export const INK: Rgb = [24, 24, 24];

export const px = (value: string) => Number.parseFloat(value) || 0;

export const luminance = ([red, green, blue]: Rgb) =>
  (0.299 * red + 0.587 * green + 0.114 * blue) / 255;

export const hex = (color: Rgb) =>
  `#${color.map((channel) => Math.round(channel).toString(16).padStart(2, "0")).join("")}`;

export const sameColor = (a: Rgb, b: Rgb) =>
  a.every((channel, index) => Math.abs(channel - b[index]) < 3);

export const isDark = (color: Rgb) => luminance(color) < 0.5;

export const contrasts = (a: Rgb, b: Rgb) => Math.abs(luminance(a) - luminance(b)) >= 0.2;

const strength = (color: Rgb) => Math.max(...color) - Math.min(...color);

const mixed = (color: Rgb, other: Rgb, share: number) =>
  color.map((channel, index) => channel * share + other[index] * (1 - share)) as Rgb;

function brightness(color: Rgb) {
  const [red, green, blue] = color.map((channel) => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

function ratio(a: Rgb, b: Rgb) {
  const [one, two] = [brightness(a), brightness(b)];
  return (Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05);
}

export function textOnLight(color: Rgb, behind: Rgb, wanted: number): Rgb {
  const grey = 255 * (1 - luminance(color)) * 0.9;
  let out: Rgb = strength(color) <= 24 ? [grey, grey, grey] : color;
  while (ratio(out, behind) < wanted && luminance(out) > 0.02) out = mixed(out, [0, 0, 0], 0.94);
  return out;
}

export const surfaceOnLight = (color: Rgb): Rgb =>
  strength(color) <= 80 ? mixed(color, WHITE, 0.07) : color;

export function lineOnLight(color: Rgb, behind: Rgb): Rgb {
  if (strength(color) > 24) return color;
  const grey = 255 * (1 - Math.abs(luminance(color) - luminance(behind)) * 0.9);
  return [grey, grey, grey];
}

function parseColor(value: string): [number, number, number, number] | null {
  const match = /^rgba?\(([^)]+)\)$/.exec(value.trim());
  if (match) {
    const parts = match[1]
      .split(/[\s,/]+/)
      .filter(Boolean)
      .map(Number);
    if (parts.length >= 3 && parts.every(Number.isFinite)) {
      return [parts[0], parts[1], parts[2], parts[3] ?? 1];
    }
  }
  if (!value || value === "transparent" || value === "none") return null;
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  if (!pen) return null;
  pen.fillStyle = value;
  pen.fillRect(0, 0, 1, 1);
  const [red, green, blue, alpha] = pen.getImageData(0, 0, 1, 1).data;
  return [red, green, blue, alpha / 255];
}

export function over(value: string, behind: Rgb): Rgb | null {
  const color = parseColor(value);
  if (!color || color[3] < 0.04) return null;
  return mixed([color[0], color[1], color[2]], behind, color[3]);
}

export function painted(style: CSSStyleDeclaration, behind: Rgb): Rgb | null {
  const color = over(style.backgroundColor, behind);
  if (color) return color;
  const gradient = /gradient\(.*?(rgba?\([^)]+\))/.exec(style.backgroundImage);
  return gradient ? over(gradient[1], behind) : null;
}
