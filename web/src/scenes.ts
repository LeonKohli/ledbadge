/**
 * What can run on the panel besides the name. On the badge each scene has a
 * number, see core/src/scene.rs: 0 is none, patterns start at 1 in the order
 * of their lines, effects start at 200, and the film is 255.
 */

export const FILM = 255;
const FIRST_EFFECT = 200;

/** In the order of `EFFECTS` in core/src/effect.rs, where the tesseract is called 4D to fit the panel. */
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
].map((title, i) => ({ title, scene: FIRST_EFFECT + i }));

/** The line of a pattern, because its number changes with the list, or the number of an effect or the film. */
export type Scene = string | number;

/** The scene to a number on a badge with these patterns. */
export function sceneOf(number: number, patterns: readonly string[]): Scene | null {
  return isEffect(number) || number === FILM ? number : (patterns[number - 1] ?? null);
}

export function isEffect(scene: unknown): scene is number {
  return effects.some((effect) => effect.scene === scene);
}
