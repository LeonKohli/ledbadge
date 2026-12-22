import { DEFAULT_PAGE, type Page } from "../src/name.ts";
import { HEIGHT } from "../src/panel.ts";
import { BadgeClient } from "../src/protocol.ts";
import { Simulator } from "../src/simulator.ts";

/** A client with its own simulated badge. */
export function newBadge(): { badge: BadgeClient; simulator: Simulator } {
  const simulator = new Simulator();
  return { badge: new BadgeClient(simulator), simulator };
}

/** A page with one level everywhere. Pictures need no canvas, unlike text. */
export function picturePage(width: number, level: number): Page {
  const levels = Array(width * HEIGHT).fill(level);
  return { ...DEFAULT_PAGE, picture: { width, levels }, entrance: 0 };
}
