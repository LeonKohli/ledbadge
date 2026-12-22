/** Turns text into the pictures that the badge stores, see core/src/name_pages.rs. */

import { HEIGHT, MAX_LEVEL, WIDTH } from "./panel.ts";
import { MAX_NAME_BYTES } from "./protocol.ts";

/** Text is drawn this many times larger and then averaged down to the panel. */
const SCALE = 8;
/** Text that is wider than the panel is condensed to no less than this share of its width. */
const MIN_CONDENSED = 0.7;
const MAX_COLUMNS = 1000;
export const MAX_PAGES = 8;

const SCROLL = 1;
/** In the order of `TextEffect` in core/src/name_pages.rs. */
export const MOTIONS = ["None", "Scroll", "Shine", "Breathe"] as const;
/** In the order of `Entrance` in core/src/motion.rs. */
export const ENTRANCES = ["None", "Drop", "Spring", "Flip", "Slam", "Swarm", "Dissolve"] as const;
/** The font files are declared in style.css. */
export const FONTS = {
  Bold: "800 100px Barlow, sans-serif",
  Condensed: "700 100px 'Barlow Condensed', sans-serif",
  Typewriter: "700 100px 'JetBrains Mono', monospace",
  Slab: "700 100px 'Roboto Slab', serif",
} as const;

export interface Page {
  text: string;
  /** Replaces the text if it was drawn by hand or comes from a badge. */
  picture: Picture | null;
  font: keyof typeof FONTS;
  /** Index into `MOTIONS`. */
  motion: number;
  /** Index into `ENTRANCES`. */
  entrance: number;
  /** How long the page stays when there are several. */
  seconds: number;
}

export const DEFAULT_PAGE: Page = {
  text: "Your name",
  picture: null,
  font: "Condensed",
  motion: 0,
  entrance: 1,
  seconds: 8,
};

export interface Picture {
  width: number;
  levels: readonly number[];
}

/** Draws text at the full height of the panel. If it is a little too wide and may not scroll, it is condensed. */
function draw(text: string, font: string, mayScroll: boolean): Picture {
  const canvas = new OffscreenCanvas(1, 1);
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) throw new Error("This browser cannot draw text");
  context.font = font;
  const measured = context.measureText(text);
  const { actualBoundingBoxAscent: ascent, actualBoundingBoxDescent: descent } = measured;
  const { actualBoundingBoxLeft: left, actualBoundingBoxRight: right } = measured;
  if (left + right <= 0 || ascent + descent <= 0) return { width: 0, levels: [] };

  const zoom = (HEIGHT * SCALE) / (ascent + descent);
  const natural = Math.min(Math.ceil(((left + right) * zoom) / SCALE), MAX_COLUMNS);
  const width = !mayScroll && natural * MIN_CONDENSED <= WIDTH ? Math.min(natural, WIDTH) : natural;
  // Resizing a canvas also resets its font.
  canvas.width = width * SCALE;
  canvas.height = HEIGHT * SCALE;
  context.font = font;
  context.fillStyle = "#fff";
  context.scale((zoom * width) / natural, zoom);
  context.fillText(text, left, ascent);

  const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
  const levels = new Array<number>(width * HEIGHT).fill(0);
  for (let x = 0; x < width; x++) {
    for (let y = 0; y < HEIGHT; y++) {
      const light = averageLight(data, canvas.width * 4, x * SCALE, y * SCALE);
      // On LEDs, dim edges look like part of the letter and blur it. The
      // constants were chosen by eye on the badge.
      levels[x * HEIGHT + y] = light < 0.25 ? 0 : Math.round(light ** 0.8 * MAX_LEVEL);
    }
  }
  return { width, levels };
}

/** The mean brightness of a square of `SCALE` pixels, 0 to 1. The brightest channel counts, so that coloured emoji show. */
function averageLight(data: Uint8ClampedArray, stride: number, left: number, top: number): number {
  let sum = 0;
  for (let y = top; y < top + SCALE; y++) {
    for (let x = left; x < left + SCALE; x++) {
      const at = y * stride + x * 4;
      const [r = 0, g = 0, b = 0, a = 0] = data.subarray(at, at + 4);
      sum += (Math.max(r, g, b) * a) / 255;
    }
  }
  return sum / (SCALE * SCALE * 255);
}

/** Loads all fonts, because drawing on a canvas does not wait for them. */
export async function loadFonts(): Promise<void> {
  // One character of each file: Latin and Latin Extended.
  await Promise.all(Object.values(FONTS).map((font) => document.fonts.load(font, "Aäł")));
}

/** Checks a page from the browser's storage. Null if it is damaged. */
export function parsePage(value: unknown): Page | null {
  if (typeof value !== "object" || value === null) return null;
  if (!("text" in value && "font" in value && "motion" in value)) return null;
  if (!("picture" in value && "entrance" in value && "seconds" in value)) return null;
  const { text, font, motion, entrance, seconds } = value;
  if (typeof text !== "string" || !isFont(font) || typeof motion !== "number") return null;
  if (typeof entrance !== "number" || typeof seconds !== "number") return null;
  return { text, picture: parsePicture(value.picture), font, motion, entrance, seconds };
}

function parsePicture(value: unknown): Picture | null {
  if (typeof value !== "object" || value === null || !("width" in value && "levels" in value)) return null;
  const { width, levels } = value;
  if (typeof width !== "number" || !Array.isArray(levels) || levels.length !== width * HEIGHT) return null;
  return { width, levels: levels.map((level) => Number(level) & 15) };
}

export function isFont(value: unknown): value is keyof typeof FONTS {
  return typeof value === "string" && value in FONTS;
}

export function pictureOf(page: Page): Picture {
  return page.picture ?? draw(page.text, FONTS[page.font], page.motion === SCROLL);
}

/** Whether the text runs across the panel, by choice or because it is too wide. */
export function scrolls(page: Page): boolean {
  return page.motion === SCROLL || pictureOf(page).width > WIDTH;
}

/** Throws an error for the user if the pages are too long for the badge. */
export function encodeName(pages: readonly Page[]): Uint8Array {
  const shown = pages
    .map((page) => ({ page, picture: pictureOf(page) }))
    .filter(({ picture }) => picture.width > 0);
  const bytes = [shown.length];
  for (const { page, picture } of shown) {
    const { width } = picture;
    bytes.push(width & 255, width >> 8, page.motion | (page.entrance << 4), page.seconds);
  }
  for (const { picture } of shown) {
    for (let at = 0; at < picture.levels.length; at += HEIGHT) {
      for (let y = 0; y < HEIGHT; y += 2) {
        const below = y + 1 < HEIGHT ? (picture.levels[at + y + 1] ?? 0) : 0;
        bytes.push((picture.levels[at + y] ?? 0) | (below << 4));
      }
    }
  }
  if (bytes.length > MAX_NAME_BYTES) throw new Error("The text is too long for the badge. Shorten a page");
  return Uint8Array.from(bytes);
}

/** The pages on a badge. They hold pictures only, because the badge does not know the text. */
export function decodeName(bytes: Uint8Array): Page[] {
  const count = bytes[0] ?? 0;
  let at = 1 + count * 4;
  return Array.from({ length: count }, (_, i) => {
    const [low = 0, high = 0, look = 0, seconds = 5] = bytes.subarray(1 + i * 4);
    const width = low | (high << 8);
    const levels: number[] = [];
    for (let x = 0; x < width; x++, at += 6) {
      for (let y = 0; y < HEIGHT; y++) levels.push(((bytes[at + (y >> 1)] ?? 0) >> (y % 2 ? 4 : 0)) & 15);
    }
    return {
      ...DEFAULT_PAGE,
      text: "",
      picture: { width, levels },
      motion: look & 15,
      entrance: look >> 4,
      seconds,
    };
  });
}
