/**
 * What can run on the panel besides the name. On the badge each scene has a
 * number, see core/src/scene.rs: 0 is none, patterns start at 1 in the order
 * of their lines, 100 is all scenes in turn, effects start at 200, Bad Apple
 * is 254 and the film 255.
 */

export const FILM = 255;
/** Only behind the name. */
export const ALL_IN_TURN = 100;
const FIRST_EFFECT = 200;

/** In the order of `EFFECTS` in core/src/effect.rs, where the tesseract is called 4D to fit the panel. Bad Apple follows them. */
export const effects = [
  "Ink",
  "Spin",
  "Swarm",
  "Sand",
  "Water",
  "Coral",
  "Flag",
  "Donut",
  "Tesseract",
  "Lava",
  "Julia",
  "Tunnel",
  "Chaos",
]
  .map((title, i) => ({ title, scene: FIRST_EFFECT + i }))
  .concat({ title: "Bad Apple", scene: 254 });

/** The line of a pattern, because its number changes with the list, or the number of anything else. */
export type Scene = string | number;

/** The scene to a number on a badge with these patterns. */
export function sceneOf(number: number, patterns: readonly string[]): Scene | null {
  return hasFixedNumber(number) ? number : (patterns[number - 1] ?? null);
}

/** Whether this is a scene other than a pattern. */
export function hasFixedNumber(scene: unknown): scene is number {
  return scene === FILM || scene === ALL_IN_TURN || effects.some((effect) => effect.scene === scene);
}
