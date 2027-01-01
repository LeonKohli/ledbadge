/** Reads pictures and videos in the browser and crops them to the panel. */

import type { Frame, Pace } from "./film.ts";
import { HEIGHT, PIXELS, WIDTH } from "./panel.ts";

/** The longest side of a decoded frame in pixels. It leaves enough detail to zoom in. */
const MAX_SIDE = 320;
const MAX_MILLIS = 60_000;
/** The frames of an animation have sharp edges and their own rhythm. A video is smooth, so fewer frames are enough. */
const ANIMATION: Pace = { frameMillis: 40, blends: false };
const VIDEO: Pace = { frameMillis: 80, blends: true };
/** One LED is the average of this many samples in each direction. */
const SAMPLES = 4;
/** An exponent for the brightness. A film needs more contrast on LEDs than on a screen to look the same. */
const CONTRAST = 1.4;

/** A picture, GIF or video in shades of grey. */
export interface Clip {
  width: number;
  height: number;
  /** 0 to 255, row by row. A frame that stays is the same array several times. */
  frames: Uint8Array[];
  pace: Pace;
}

/** The part of a clip that is shown. */
export interface Crop {
  /** At 1 the clip is as wide as the panel. */
  zoom: number;
  /** Where the panel lies on the clip, from 0 (left or top edge) to 1 (right or bottom edge). */
  x: number;
  y: number;
  isInverted: boolean;
}

export async function openClip(file: File): Promise<Clip> {
  const video = file.type.startsWith("video/") ? await loadVideoReader() : null;
  try {
    if (video) return await openVideo(video.readVideo(file, MAX_SIDE, VIDEO.frameMillis, MAX_MILLIS));
    // Firefox throws on an empty type, which a dropped file can have.
    if (file.type && "ImageDecoder" in window && (await ImageDecoder.isTypeSupported(file.type))) {
      return await openAnimation(file);
    }
    const bitmap = await createImageBitmap(file);
    const converter = greyConverter(bitmap.width, bitmap.height);
    return { ...converter.size, frames: [converter.toGrey(bitmap)], pace: ANIMATION };
  } catch {
    throw new Error("The browser cannot open this file. Try a picture, GIF or MP4");
  }
}

/** It is large, so only those who open a video load it. */
async function loadVideoReader(): Promise<typeof import("./video.ts")> {
  try {
    return await import("./video.ts");
  } catch {
    throw new Error("A part of the app did not load. Check your connection, reload the page and try again");
  }
}

/** Scales pictures of one size down to `MAX_SIDE` and converts them to grey. */
function greyConverter(width: number, height: number) {
  const scale = Math.min(MAX_SIDE / Math.max(width, height), 1);
  const size = {
    width: Math.max(Math.round(width * scale), 1),
    height: Math.max(Math.round(height * scale), 1),
  };
  const canvas = new OffscreenCanvas(size.width, size.height);
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) throw new Error("This browser cannot draw on a canvas");
  context.imageSmoothingQuality = "high";
  const drawOn = (background: string, source: CanvasImageSource): Uint8Array => {
    context.fillStyle = background;
    context.fillRect(0, 0, size.width, size.height);
    context.drawImage(source, 0, 0, size.width, size.height);
    const { data } = context.getImageData(0, 0, size.width, size.height);
    const grey = new Uint8Array(size.width * size.height);
    for (let i = 0; i < grey.length; i++) {
      const at = i * 4;
      grey[i] = 0.3 * (data[at] ?? 0) + 0.59 * (data[at + 1] ?? 0) + 0.11 * (data[at + 2] ?? 0);
    }
    return grey;
  };
  let background = "";
  const toGrey = (source: CanvasImageSource): Uint8Array => {
    // A dark logo on a transparent background would vanish on black.
    background ||= drawOn("#000", source).some((level) => level > 40) ? "#000" : "#fff";
    return drawOn(background, source);
  };
  return { size, toGrey };
}

/** Repeats each picture of an animation for as long as it is shown. */
async function openAnimation(file: File): Promise<Clip> {
  const decoder = new ImageDecoder({ data: file.stream(), type: file.type });
  await decoder.tracks.ready;
  await decoder.completed;
  const count = decoder.tracks.selectedTrack?.frameCount ?? 1;
  const frames: Uint8Array[] = [];
  let converter: ReturnType<typeof greyConverter> | null = null;
  let endsAt = 0;
  for (let i = 0; i < count && endsAt < MAX_MILLIS; i++) {
    const { image } = await decoder.decode({ frameIndex: i });
    converter ??= greyConverter(image.displayWidth, image.displayHeight);
    const grey = converter.toGrey(image);
    // The duration is in microseconds and can be 0.
    endsAt += Math.max((image.duration ?? 0) / 1000, 20);
    image.close();
    if (count === 1) frames.push(grey);
    else while (frames.length * ANIMATION.frameMillis < endsAt) frames.push(grey);
  }
  decoder.close();
  if (!converter) throw new Error("The file has no frames");
  return { ...converter.size, frames, pace: ANIMATION };
}

async function openVideo(pictures: AsyncIterable<HTMLCanvasElement | OffscreenCanvas>): Promise<Clip> {
  const frames: Uint8Array[] = [];
  let converter: ReturnType<typeof greyConverter> | null = null;
  for await (const picture of pictures) {
    converter ??= greyConverter(picture.width, picture.height);
    frames.push(converter.toGrey(picture));
  }
  if (!converter) throw new Error("The file has no frames");
  return { ...converter.size, frames, pace: VIDEO };
}

/** Renders the cropped clip for the panel and stretches its contrast to the full range. */
export function renderClip(clip: Clip, crop: Crop): Frame[] {
  const step = clip.width / (WIDTH * crop.zoom);
  const left = (clip.width - WIDTH * step) * crop.x;
  const top = (clip.height - HEIGHT * step) * crop.y;
  // For each LED, where its samples lie in a frame. -1 is outside of the clip.
  const samplesOf = Array.from({ length: PIXELS }, (_, i) =>
    Array.from({ length: SAMPLES ** 2 }, (__, sample) => {
      const x = Math.floor(left + ((i % WIDTH) + ((sample % SAMPLES) + 0.5) / SAMPLES) * step);
      const y = Math.floor(
        top + (Math.floor(i / WIDTH) + (Math.floor(sample / SAMPLES) + 0.5) / SAMPLES) * step,
      );
      return x >= 0 && x < clip.width && y >= 0 && y < clip.height ? y * clip.width + x : -1;
    }),
  );
  const isOutside = samplesOf.map((samples) => samples.every((at) => at < 0));
  const rendered = new Map<Uint8Array, Frame>();
  for (const grey of new Set(clip.frames)) {
    rendered.set(
      grey,
      Float32Array.from(samplesOf, (samples) => {
        let light = 0;
        for (const at of samples) light += (grey[at] ?? 0) ** 2;
        return Math.sqrt(light / samples.length) / 255;
      }),
    );
  }
  // The darkest and the brightest 3 % become fully dark and fully lit.
  const inside = [...rendered.values()].flatMap((frame) => [...frame].filter((_, i) => !isOutside[i]));
  const sorted = Float32Array.from(inside).sort();
  const dark = sorted[Math.floor(sorted.length * 0.03)] ?? 0;
  const bright = Math.max(sorted[Math.floor(sorted.length * 0.97)] ?? 1, dark + 0.05);
  for (const [grey, frame] of rendered) {
    rendered.set(
      grey,
      frame.map((brightness, i) => {
        if (isOutside[i]) return 0;
        const share = Math.min(Math.max((brightness - dark) / (bright - dark), 0), 1);
        return (crop.isInverted ? 1 - share : share) ** CONTRAST;
      }),
    );
  }
  return clip.frames.map((grey) => rendered.get(grey) ?? new Float32Array(PIXELS));
}
