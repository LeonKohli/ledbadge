/**
 * The content that was last the same in the app and on the
 * badge. When the two differ later, the baseline tells which side changed.
 */

import { crc32 } from "./protocol.ts";
import { patternsFit, state } from "./state.ts";
import { load, save } from "./storage.ts";

interface Baseline {
  /** Lines, as the badge stores them. */
  patterns: string;
  brightness: number;
  backdrop: number;
  /** Checksum of the name. */
  name: number;
}

const KEY = "baseline";

export function saveBaseline(content: Partial<Omit<Baseline, "name"> & { name: Uint8Array }>): void {
  const { patterns, brightness, backdrop, name } = content;
  save(KEY, { patterns, brightness, backdrop, name: name && crc32(name) });
}

/** Before the first sync, a badge is known to have the built-in patterns. */
export function initBaseline(builtInPatterns: string): void {
  if (load(KEY) === null) saveBaseline({ patterns: builtInPatterns });
}

function loadBaseline(): Partial<Baseline> {
  const saved = load(KEY);
  return typeof saved === "object" && saved !== null ? saved : {};
}

/** The app's patterns, and those that are new on the badge as far as there is room. */
export function mergePatterns(onBadge: readonly string[]): string[] {
  const baseline = loadBaseline().patterns?.split("\n") ?? [];
  const merged = [...state.patterns];
  for (const line of onBadge) {
    // A line of the baseline that is missing here was changed or deleted in the app.
    const isNew = !baseline.includes(line) && !merged.includes(line);
    if (isNew && patternsFit([...merged, line])) merged.push(line);
  }
  return merged;
}

/** Whether only the app has changed the name since, if at all. */
export function isKnownName(onBadge: Uint8Array): boolean {
  return loadBaseline().name === crc32(onBadge);
}

/** Whether someone changed the settings with the buttons of the badge. */
export function settingsChanged(onBadge: { brightness: number; backdrop: number }): boolean {
  const { brightness, backdrop } = loadBaseline();
  return onBadge.brightness !== brightness || onBadge.backdrop !== backdrop;
}
