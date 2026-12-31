/** Decodes videos. This is a module of its own so that the library is only loaded for a video. */

import { BlobSource, CanvasSink, Input, MATROSKA, MP4, QTFF, WEBM } from "mediabunny";

/** The pictures of a video, one every `stepMillis`, upright. Each is valid until the next one. */
export async function* readVideo(
  file: File,
  maxSide: number,
  stepMillis: number,
  maxMillis: number,
): AsyncGenerator<HTMLCanvasElement | OffscreenCanvas> {
  using input = new Input({ formats: [MP4, QTFF, WEBM, MATROSKA], source: new BlobSource(file) });
  const track = await input.getPrimaryVideoTrack();
  if (!track || !(await track.canDecode())) throw new Error("The video cannot be decoded");
  const [width, height] = [await track.getDisplayWidth(), await track.getDisplayHeight()];
  const scale = Math.min(maxSide / Math.max(width, height), 1);
  const start = await track.getFirstTimestamp();
  const seconds = Math.min((await track.computeDuration()) - start, maxMillis / 1000);
  const count = Math.ceil((seconds * 1000) / stepMillis);
  const times = Array.from({ length: count }, (_, i) => start + (i * stepMillis) / 1000);
  const sink = new CanvasSink(track, { width: Math.max(Math.round(width * scale), 1), poolSize: 1 });
  for await (const picture of sink.canvasesAtTimestamps(times)) {
    if (picture) yield picture.canvas;
  }
}
