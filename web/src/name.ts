/** Turns text into the pictures that the badge stores, see core/src/name_pages.rs. */

import barlowExt600 from "../node_modules/@fontsource/barlow/files/barlow-latin-ext-600-normal.woff2" with {
  type: "file",
};
import barlowExt800 from "../node_modules/@fontsource/barlow/files/barlow-latin-ext-800-normal.woff2" with {
  type: "file",
};
import condensed from "../node_modules/@fontsource/barlow-condensed/files/barlow-condensed-latin-700-normal.woff2" with {
  type: "file",
};
import condensedExt from "../node_modules/@fontsource/barlow-condensed/files/barlow-condensed-latin-ext-700-normal.woff2" with {
  type: "file",
};
import mono from "../node_modules/@fontsource/jetbrains-mono/files/jetbrains-mono-latin-700-normal.woff2" with {
  type: "file",
};
import monoExt from "../node_modules/@fontsource/jetbrains-mono/files/jetbrains-mono-latin-ext-700-normal.woff2" with {
  type: "file",
};
import slab from "../node_modules/@fontsource/roboto-slab/files/roboto-slab-latin-700-normal.woff2" with {
  type: "file",
};
import slabExt from "../node_modules/@fontsource/roboto-slab/files/roboto-slab-latin-ext-700-normal.woff2" with {
  type: "file",
};
import { HEIGHT, MAX_LEVEL, WIDTH } from "./panel.ts";
import { MAX_NAME_BYTES } from "./protocol.ts";

/** Text is drawn this many times larger and then averaged down to the panel. */
const SCALE = 8;
/** Text that is wider than the panel is condensed to no less than this share of its width. */
const MIN_CONDENSED = 0.7;
const MAX_COLUMNS = 1000;
export const MAX_PAGES = 8;

const SCROLL = 1;
/**
 * How a page moves. The badge stores two numbers for it, `TextEffect` in
 * core/src/name_pages.rs and `Entrance` in core/src/motion.rs.
 */
export const ANIMATIONS = [
  { title: "Still", motion: 0, entrance: 0 },
  { title: "Drop", motion: 0, entrance: 1 },
  { title: "Spring", motion: 0, entrance: 2 },
  { title: "Flip", motion: 0, entrance: 3 },
  { title: "Slam", motion: 0, entrance: 4 },
  { title: "Swarm", motion: 0, entrance: 5 },
  { title: "Dissolve", motion: 0, entrance: 6 },
  { title: "Scroll", motion: SCROLL, entrance: 0 },
  { title: "Shine", motion: 2, entrance: 0 },
  { title: "Breathe", motion: 3, entrance: 0 },
] as const;
/** The files for the first characters of Barlow are in style.css, because the page uses them too. */
const FONT_FILES = [
  ["Barlow", "600", barlowExt600],
  ["Barlow", "800", barlowExt800],
  ["Barlow Condensed", "700", condensed],
  ["Barlow Condensed", "700", condensedExt],
  ["JetBrains Mono", "700", mono],
  ["JetBrains Mono", "700", monoExt],
  ["Roboto Slab", "700", slab],
  ["Roboto Slab", "700", slabExt],
] as const;
const LATIN_EXTENDED = "U+0100-02BA, U+1E00-1E9F, U+1EF2-1EFF, U+20A0-20C0";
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
  /** See `ANIMATIONS`. */
  motion: number;
  /** See `ANIMATIONS`. */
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
  const loadFile = async ([family, weight, url]: (typeof FONT_FILES)[number]): Promise<void> => {
    const isExtended = url.includes("latin-ext");
    const font = new FontFace(family, `url(${url})`, {
      weight,
      ...(isExtended ? { unicodeRange: LATIN_EXTENDED } : {}),
    });
    document.fonts.add(await font.load());
  };
  await Promise.all([document.fonts.load(FONTS.Bold), ...FONT_FILES.map(loadFile)]);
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

/** Whether the badge has to move the page to show all of it. */
export function isWide(page: Page): boolean {
  return page.motion !== SCROLL && pictureOf(page).width > WIDTH;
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
  const texts = shown.map(({ page }) => (page.picture ? null : { text: page.text, font: page.font }));
  const withTexts = [...bytes, ...new TextEncoder().encode(JSON.stringify(texts))];
  return Uint8Array.from(withTexts.length > MAX_NAME_BYTES ? bytes : withTexts);
}

/** The texts behind the pictures. The badge ignores them, but another browser can edit them. */
function decodeTexts(bytes: Uint8Array): unknown[] {
  try {
    const texts: unknown = JSON.parse(new TextDecoder().decode(bytes));
    return Array.isArray(texts) ? texts : [];
  } catch {
    // An older version of the app stored the name.
    return [];
  }
}

/** The pages on a badge. Without their texts they hold only the pictures. */
export function decodeName(bytes: Uint8Array): Page[] {
  const count = bytes[0] ?? 0;
  let at = 1 + count * 4;
  const pages = Array.from({ length: count }, (_, i) => {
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
  const texts = decodeTexts(bytes.subarray(at));
  return pages.map((page, i) => {
    const text = texts[i];
    if (typeof text !== "object" || text === null) return page;
    return parsePage({ ...page, ...text, picture: null }) ?? page;
  });
}
