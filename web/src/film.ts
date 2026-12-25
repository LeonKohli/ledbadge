/** The film for the badge, see core/src/film.rs for the format. */

import { HEIGHT, MAX_LEVEL, PIXELS, WIDTH } from "./panel.ts";
import { MAX_FILM_BYTES } from "./protocol.ts";
import { encodePictures } from "./simulator.ts";
import { load, save } from "./storage.ts";

/** Perceived brightness of each pixel, 0 to 1, row by row. */
export type Frame = Float32Array;

const HEADER = 8;

/** How shades of grey become LED levels: rounded, or dithered with a Bayer matrix or by Atkinson. */
export const DITHERINGS = ["Smooth", "Grid", "Grain"] as const;
export type Dithering = (typeof DITHERINGS)[number];

export interface Film {
  dithering: Dithering;
  bytes: Uint8Array;
}

const KEY = "film";
export let film: Film | null = null;

/** Does not call the change listeners. The caller goes on to change what is shown, which does. */
export function setFilm(next: Film | null): void {
  film = next;
  if (!next) {
    save(KEY, null);
    return;
  }
  let text = "";
  for (const byte of next.bytes) text += String.fromCharCode(byte);
  save(KEY, { dithering: next.dithering, data: btoa(text) });
}

export function restoreFilm(): void {
  film = parseFilm(load(KEY));
}

function parseFilm(value: unknown): Film | null {
  if (typeof value !== "object" || value === null || !("dithering" in value && "data" in value)) return null;
  const { data } = value;
  const dithering = DITHERINGS.find((name) => name === value.dithering);
  if (!dithering || typeof data !== "string") return null;
  try {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    // Up to version 1.2, films had another layout.
    return bytes[1] === 0 ? null : { dithering, bytes };
  } catch {
    return null;
  }
}

/** Identifies a film by its length and header, which holds a CRC-32. `start` may be longer than the header. */
export function filmId(length: number, start: Uint8Array): string {
  return `${length}:${start.slice(0, HEADER).join()}`;
}

export interface Pace {
  frameMillis: number;
  /** Fade from each frame to the next. */
  blends: boolean;
}

/** What finds no room gets less detail, and at last the frames at the end are left out. */
export function encodeFilm(
  frames: readonly Frame[],
  dithering: Dithering,
  { frameMillis, blends }: Pace,
): Uint8Array {
  const pictures = new Uint8Array(frames.length * PIXELS);
  frames.forEach((frame, n) => {
    const dots = dither(frame, dithering);
    for (let i = 0; i < PIXELS; i++) {
      const at = (i % HEIGHT) * WIDTH + Math.floor(i / HEIGHT);
      pictures[n * PIXELS + i] = Math.round((dots[at] ?? 0) * 255);
    }
  });
  const max = dithering === "Smooth" ? MAX_LEVEL : 1;
  return encodePictures(pictures, frameMillis, max, blends, MAX_FILM_BYTES);
}

const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/** Turns shades into dots that are on or off, except for "Smooth". */
function dither(frame: Frame, dithering: Dithering): Frame {
  if (dithering === "Smooth") return frame;
  // The eye averages the light of neighbouring dots, not their perceived
  // brightness, so dithering has to work with light.
  const light = frame.map((brightness) => brightness ** 2);
  if (dithering === "Grid") {
    return light.map((value, i) => {
      const threshold = BAYER[(Math.floor(i / WIDTH) % 4) * 4 + ((i % WIDTH) % 4)] ?? 0;
      return value > (threshold + 0.5) / 16 ? 1 : 0;
    });
  }
  // Atkinson: six neighbours each take an eighth of the error. The rest is
  // dropped, which adds contrast.
  return light.map((_, i) => {
    const value = light[i] ?? 0;
    const lit = value > 0.5 ? 1 : 0;
    const x = i % WIDTH;
    for (const [dx, dy] of [
      [1, 0],
      [2, 0],
      [-1, 1],
      [0, 1],
      [1, 1],
      [0, 2],
    ] as const) {
      const at = i + dy * WIDTH + dx;
      if (x + dx >= 0 && x + dx < WIDTH && at < PIXELS) light[at] = (light[at] ?? 0) + (value - lit) / 8;
    }
    return lit;
  });
}
