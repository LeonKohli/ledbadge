/**
 * The LED panel. Its pixels occur in three formats:
 *
 * - Levels, 0 to `MAX_LEVEL`, column by column. The badge stores names in them
 *   and uses them in the protocol.
 * - Light, 0 to `MAX_LIGHT`, row by row. The simulator returns it and a canvas
 *   shows it. It grows with the square of the level, because the eye perceives
 *   roughly the square root of the light.
 * - Frames of a film, see film.ts.
 */

export const WIDTH = 44;
export const HEIGHT = 11;
export const PIXELS = WIDTH * HEIGHT;

export const MAX_LEVEL = 15;
/** The firmware computes light as `level * level * brightness * brightness >> 24` with values up to 255. */
export const MAX_LIGHT = 252;
