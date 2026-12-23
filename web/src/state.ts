/**
 * What the user made and what is shown. Views change it with `change` and
 * `show`, which save it and call the listeners. Two of them bring a badge to
 * the new state with a `Sync`: the simulated one of the large display
 * (main.ts), and the connected one (device.ts). Besides these, views talk to
 * the connected badge only to draw live, show a message, steer an app, copy its
 * display or update the firmware.
 */

import { DEFAULT_PAGE, type Page, parsePage, pictureOf } from "./name.ts";
import { MAX_PATTERNS_BYTES } from "./protocol.ts";
import { hasFixedNumber, type Scene } from "./scenes.ts";
import { load, save } from "./storage.ts";

/** What the badge shows: the name, an app by its `MenuEntry`, an effect or the film, or a pattern. */
export type Showing = { name: true } | { app: number } | { scene: number } | { pattern: string };

/** What the user made. It is kept in the browser. */
interface State {
  pages: Page[];
  /** Lines like "Title: formula". */
  patterns: string[];
  /** Runs together with the name. */
  backdrop: Scene | null;
  /** 0 to 3 */
  brightness: number;
}

const KEY = "badge";
const MAX_PATTERNS = 99;

export let state: State = { pages: [DEFAULT_PAGE], patterns: [], backdrop: null, brightness: 2 };
export let showing: Showing = { name: true };
/** Whether the user has changed anything. If not, connecting takes over what is on the badge. */
export let hasUserContent = false;

/** Whether the user has written or drawn a name, so that the placeholder is gone. */
export function hasOwnName(): boolean {
  return state.pages.some(
    (page) => (page.picture !== null || page.text !== DEFAULT_PAGE.text) && pictureOf(page).width > 0,
  );
}

const listeners = new Set<() => void>();

/** Calls `listener` after every change to the state, the film or what is shown. */
export function onChange(listener: () => void): void {
  listeners.add(listener);
}

/** Calls the listeners. `change` and `show` do it by themselves. */
export function notifyChange(): void {
  for (const listener of listeners) listener();
}

export function change(changes: Partial<State>): void {
  state = { ...state, ...changes };
  hasUserContent = true;
  save(KEY, state);
  notifyChange();
}

/** Changes a page and shows the name, so that the user sees the result. */
export function changePage(index: number, changes: Partial<Page>): void {
  showing = { name: true };
  change({ pages: state.pages.map((page, i) => (i === index ? { ...page, ...changes } : page)) });
}

export function show(what: Showing): void {
  showing = what;
  notifyChange();
}

/** Loads the saved state. Until something was saved, the patterns are the built-in ones. */
export function restore(builtInPatterns: string[]): void {
  state = { ...state, patterns: builtInPatterns };
  const saved = load(KEY);
  if (typeof saved !== "object" || saved === null) return;
  if (!("pages" in saved && "patterns" in saved && "backdrop" in saved && "brightness" in saved)) return;
  const { backdrop, brightness } = saved;
  const pages = Array.isArray(saved.pages) ? saved.pages.map(parsePage).filter((page) => page !== null) : [];
  const patterns = Array.isArray(saved.patterns)
    ? saved.patterns.filter((line) => typeof line === "string")
    : builtInPatterns;
  const isScene = hasFixedNumber(backdrop) || (typeof backdrop === "string" && patterns.includes(backdrop));
  state = {
    pages: pages.length > 0 ? pages : [DEFAULT_PAGE],
    patterns,
    backdrop: isScene ? backdrop : null,
    brightness: typeof brightness === "number" ? brightness : 2,
  };
  hasUserContent = true;
}

/** Splits a pattern line by the same rule as `title` in core/src/pattern.rs. */
export function splitPattern(line: string): { title: string; formula: string } {
  const colon = line.indexOf(":");
  const title = line.slice(0, Math.max(colon, 0));
  // This colon belongs to a condition, "a ? b : c".
  if (title === "" || title.includes("?")) return { title: "", formula: line };
  return { title, formula: line.slice(colon + 1).trim() };
}

export function patternTitle(line: string): string {
  return splitPattern(line).title || "Untitled";
}

/** Whether a pattern reacts to something, see core/src/pattern.rs. It can only do that on its own. */
export function isApp(line: string): boolean {
  return /\b([abp]|in)\b/.test(splitPattern(line).formula);
}

export function patternsFit(patterns: readonly string[]): boolean {
  const { length } = new TextEncoder().encode(patterns.join("\n"));
  return patterns.length <= MAX_PATTERNS && length <= MAX_PATTERNS_BYTES;
}
