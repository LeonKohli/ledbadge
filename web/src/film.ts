/** Encodes films for the badge, see core/src/film.rs for the format. */

import { HEIGHT, MAX_LEVEL, PIXELS, WIDTH } from "./panel.ts";
import { crc32, MAX_FILM_BYTES } from "./protocol.ts";
import { load, save } from "./storage.ts";

export const FRAME_MILLIS = 40;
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
    return { dithering, bytes: Uint8Array.from(atob(data), (c) => c.charCodeAt(0)) };
  } catch {
    return null;
  }
}

/** Identifies a film by its length and header, which holds a CRC-32. `start` may be longer than the header. */
export function filmId(length: number, start: Uint8Array): string {
  return `${length}:${start.slice(0, HEADER).join()}`;
}

/** Stores what changes from frame to frame. Frames at the end that find no room are left out. */
export function encodeFilm(frames: readonly Frame[], dithering: Dithering): Uint8Array {
  const halves: number[] = [];
  let count = 0;
  let before: Uint8Array = new Uint8Array(PIXELS);
  for (const frame of frames) {
    const levels = toLevels(frame, dithering, before);
    const changes = encodeChanges(before, levels);
    if ((halves.length + changes.length) / 2 > MAX_FILM_BYTES - HEADER) break;
    halves.push(...changes);
    before = levels;
    count += 1;
  }
  const bytes = new Uint8Array(HEADER + Math.ceil(halves.length / 2));
  halves.forEach((half, i) => {
    const at = HEADER + (i >> 1);
    bytes[at] = (bytes[at] ?? 0) | (half << (i % 2 ? 4 : 0));
  });
  const header = new DataView(bytes.buffer);
  header.setUint16(0, FRAME_MILLIS, true);
  header.setUint16(2, count, true);
  header.setUint32(4, crc32(bytes.subarray(HEADER)), true);
  return bytes;
}

/** The changes from one frame to the next as half bytes. Both frames hold levels, row by row. */
function encodeChanges(before: Uint8Array, levels: Uint8Array): number[] {
  const halves: number[] = [];
  let same = 0;
  for (let i = 0; i < PIXELS; i++) {
    const at = (i % HEIGHT) * WIDTH + Math.floor(i / HEIGHT);
    const change = (before[at] ?? 0) ^ (levels[at] ?? 0);
    if (change === 0) {
      same += 1;
      continue;
    }
    for (; same > 0; same -= Math.min(same, 15)) halves.push(0, Math.min(same, 15) - 1);
    halves.push(change);
  }
  if (same > 0) halves.push(0, 15);
  return halves;
}

const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/** The levels for a frame, row by row. `before` are those of the previous frame. */
function toLevels(frame: Frame, dithering: Dithering, before: Uint8Array): Uint8Array {
  if (dithering === "Smooth") {
    // Small changes are mostly noise of the video. Keeping the old level avoids
    // flicker, and pixels that stay the same need no space.
    return Uint8Array.from(frame, (brightness, i) => {
      const last = before[i] ?? 0;
      return Math.abs(brightness * MAX_LEVEL - last) < 0.8 ? last : Math.round(brightness * MAX_LEVEL);
    });
  }
  // The eye averages the light of neighbouring dots, not their perceived
  // brightness, so dithering has to work with light.
  const light = frame.map((brightness) => brightness ** 2);
  if (dithering === "Grid") {
    return Uint8Array.from(light, (value, i) => {
      const threshold = BAYER[(Math.floor(i / WIDTH) % 4) * 4 + ((i % WIDTH) % 4)] ?? 0;
      return value > (threshold + 0.5) / 16 ? MAX_LEVEL : 0;
    });
  }
  // Atkinson: six neighbours each take an eighth of the error. The rest is
  // dropped, which adds contrast.
  return Uint8Array.from(light, (_, i) => {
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
    return lit * MAX_LEVEL;
  });
}
