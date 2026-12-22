/**
 * The creature with fur that can be stroked. All of its hairs are drawn, 40,000 of them, and nothing lies
 * under them but the skin. The light on each hair comes from Blender, so the fur looks
 * like the picture that it replaces, and only the shadows that change are worked out here. The rest of the
 * creature stays a picture, behind the fur, and the hairs know its shape: they pass in front of the badge and
 * the feet, or behind.
 */

import { dot, Groom, type Vector } from "./groom.ts";
import barePicture from "./pictures/bare.avif";
import furFile from "./pictures/fur.bin" with { type: "file" };

/** How finely a hair is drawn along its length. */
const SEGMENTS = 8;
/** More pixels than this were not rendered. */
const MAX_WIDTH = 1420;
/** Frames that take longer than this are slow. After so many more slow than fast ones, the picture comes back. */
const SLOW = { millis: 40, frames: 20 };
/** Half the width, depth and height of the fur. */
const FUR: Vector = { x: 6.4, y: 5.7, z: 6.6 };
/** Places in fur.bin are whole numbers. */
const UNITS_PER_CENTIMETRE = 2000;

/**
 * The direction of the brightest lamp, and how the shadows that it throws are taken: half the width and depth
 * of the room, and the pixels of the map.
 */
const LAMP: Vector = { x: -0.3267, y: -0.7935, z: 0.5134 };
const SHADOWS = { width: 9.5, depth: 12, pixels: 768 };

/** The share of the lamp that gets through the fur in front of a place: the deeper it lies, the less. */
const LIGHT = `
uniform highp sampler2D shadows;
uniform mat4 lamp;

float light(highp sampler2D map, vec3 at, int looks, float blur) {
  vec3 place = (lamp * vec4(at, 1)).xyz * 0.5 + 0.5;
  float sum = 0.0;
  for (int i = 0; i < looks; i++) {
    float angle = 2.4 * float(i);
    vec2 beside = vec2(cos(angle), sin(angle)) * sqrt((float(i) + 0.5) / float(looks)) * blur;
    float depth = (place.z - texture(map, place.xy + beside).r) * ${2 * SHADOWS.depth}.0;
    sum += exp(-1.6 * max(depth - 0.1, 0.0));
  }
  return sum / float(looks);
}`;

const hairShader = (isLit: boolean): string => `#version 300 es
in uint lock;
in mat4x3 offsets;
in mat2x3 amounts;
uniform highp sampler2D locks;
uniform mat4 view;
uniform vec2 size;
uniform float reach;
uniform vec3 tints[35];
out vec3 tint;
${isLit ? LIGHT : ""}
uniform highp sampler2D shadowsAtRest;
uniform highp sampler2D locksAtRest;
uniform vec3 eye;

const float RADIUS = 0.018;
/** The case of the badge: half its width, its bottom and top, and its front and back. */
const vec3 CASE = vec3(4.65, -0.55, 2.55);
const vec2 CASE_DEPTH = vec2(-5.62, -4.8);

float random(float seed) {
  return fract(sin(seed * 12.9898) * 43758.5453);
}

/** A hair that points at the viewer looks darker than one that shows its side. */
float shine(vec3 at, vec3 along) {
  float ahead = dot(normalize(eye - at), normalize(along));
  return pow(1.02 - ahead * ahead, 0.25);
}

void main() {
  float t = float(gl_VertexID / 2) / float(${SEGMENTS});
  // A cubic curve through the root and three joints, and its direction.
  vec4 share = vec4((1.0 - t) * (1.0 - 3.0 * t) * (2.0 - 3.0 * t), 9.0 * t * (1.0 - t) * (2.0 - 3.0 * t),
    9.0 * t * (1.0 - t) * (3.0 * t - 1.0), t * (3.0 * t - 1.0) * (3.0 * t - 2.0)) / 2.0;
  vec4 turn = vec4(-27.0 * t * t + 36.0 * t - 11.0, 81.0 * t * t - 90.0 * t + 18.0,
    -81.0 * t * t + 72.0 * t - 9.0, 27.0 * t * t - 18.0 * t + 2.0) / 2.0;
  float seed = float(gl_InstanceID);
  vec3 stray = vec3(random(seed), random(seed + 0.3), random(seed + 0.6)) - 0.5;
  vec3 at = vec3(0);
  vec3 along = vec3(0);
  vec3 atRest = vec3(0);
  vec3 alongAtRest = vec3(0);
  for (int i = 0; i < 4; i++) {
    vec4 joint = texelFetch(locks, ivec2(2 * i, lock >> 1), 0);
    vec4 turned = texelFetch(locks, ivec2(2 * i + 1, lock >> 1), 0);
    vec3 offset = offsets[i] * reach;
    offset += 2.0 * cross(turned.xyz, cross(turned.xyz, offset) + turned.w * offset);
    // Hairs of a ruffled lock no longer lie side by side.
    vec3 place = joint.xyz + offset + stray * joint.w * 0.04 * float(i);
    at += place * share[i];
    along += place * turn[i];
    vec3 placeAtRest = texelFetch(locksAtRest, ivec2(2 * i, lock >> 1), 0).xyz + offsets[i] * reach;
    atRest += placeAtRest * share[i];
    alongAtRest += placeAtRest * turn[i];
  }
  bool isOver = (lock & 1u) == 1u;
  if (abs(at.x) < CASE.x && at.z > CASE.y && at.z < CASE.z) {
    at.y = isOver ? min(at.y, CASE_DEPTH.x) : max(at.y, CASE_DEPTH.y);
  }

  gl_Position = view * vec4(at, 1);
  vec4 ahead = view * vec4(at + along * 0.01, 1);
  vec2 direction = normalize((ahead.xy / ahead.w - gl_Position.xy / gl_Position.w) * size + 1e-6);
  float radius = RADIUS * (1.0 - 0.8 * t * t) * length(vec3(view[0][0], view[1][0], view[2][0])) / gl_Position.w * size.x / 2.0;
  float side = float(gl_VertexID % 2) * 2.0 - 1.0;
  // A hair thinner than a pixel would fall apart into dots.
  vec2 across = vec2(-direction.y, direction.x) * side * max(radius, 0.5);
  gl_Position.xy += across * 2.0 / size * gl_Position.w;

  tint = vec3(0);
  for (int i = 0; i < 5; i++) {
    float near = max(0.0, 1.0 - abs(t * 4.0 - float(i)));
    vec3 here = tints[i];
    for (int j = 0; j < 6; j++) here += amounts[j / 3][j % 3] * tints[5 * j + 5 + i];
    tint += near * here;
  }
  ${
    isLit
      ? `// The colour has the light of the fur at rest in it, so only the change counts.
  float now = light(shadows, at, 8, 0.02);
  float before = light(shadowsAtRest, atRest, 8, 0.02);
  tint *= min(pow((0.35 + now) / (0.35 + before), 0.45), 1.25) * shine(at, along) / shine(atRest, alongAtRest);
  // Dark red that comes into the light would glow, but fur turns orange there.
  tint = mix(tint, max(tint, tints[3]), clamp(0.7 * (now - before), 0.0, 1.0));`
      : ""
  }
}`;

const HAIR_COLOR = `#version 300 es
precision highp float;
in vec3 tint;
out vec4 color;

void main() {
  color = vec4(tint, 1);
}`;

/** What hides hairs is a part of the picture behind them, so the canvas has nothing but the shadow of the fur there. */
const SOLID_SHADER = `#version 300 es
in vec3 at;
uniform mat4 view;
out vec3 place;

void main() {
  place = at / ${UNITS_PER_CENTIMETRE}.0;
  gl_Position = view * vec4(place, 1);
}`;

const SOLID_COLOR = `#version 300 es
precision highp float;
in vec3 place;
out vec4 color;
${LIGHT}

void main() {
  bool isFoot = place.z < -5.4 && place.z > -7.49;
  color = vec4(0.86, 0.4, 0, 1) * (isFoot ? 0.8 * (1.0 - light(shadows, place, 48, 0.035)) : 0.0);
}`;

interface Header {
  strands: number;
  locks: number;
  reach: number;
  view: number[];
  /** From the picture back into the room, and the place of the camera. */
  back: number[];
  eye: [number, number, number];
  tints: number[];
  solids: number;
  faces: number;
}

/**
 * Opens fur.bin. After gzip, it has the length of the header, the header as JSON, and arrays without gaps, in the
 * order in which `take` is called.
 */
async function readFur(): Promise<{ header: Header; take: (bytes: number) => ArrayBuffer }> {
  const { body } = await fetch(furFile);
  if (!body) throw new Error("The fur is missing");
  const file = await new Response(body.pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
  let read = 0;
  const take = (bytes: number): ArrayBuffer => {
    read += bytes;
    return file.slice(read - bytes, read);
  };
  const [length = 0] = new Uint32Array(take(4));
  return { header: JSON.parse(new TextDecoder().decode(take(length))), take };
}

function link(gl: WebGL2RenderingContext, vertex: string, fragment: string): WebGLProgram {
  const program = gl.createProgram();
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(type);
    if (!shader) throw new Error("The graphics context was lost");
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    throw new Error(`The shader does not work here: ${gl.getProgramInfoLog(program)}`);
  }
  return program;
}

/** Draws the fur on `canvas`. The function that it returns draws it with the locks at the given places. */
function initDrawing(
  gl: WebGL2RenderingContext,
  { strands, locks, reach, view, eye, tints, solids, faces }: Header,
  take: (bytes: number) => ArrayBuffer,
): (places: Float32Array<ArrayBuffer>) => void {
  const fill = (target: number, bytes: number): void => {
    gl.bindBuffer(target, gl.createBuffer());
    gl.bufferData(target, take(bytes), gl.STATIC_DRAW);
  };

  const solid = link(gl, SOLID_SHADER, SOLID_COLOR);
  const solidShape = gl.createVertexArray();
  gl.bindVertexArray(solidShape);
  fill(gl.ARRAY_BUFFER, solids * 6);
  const corner = gl.getAttribLocation(solid, "at");
  gl.enableVertexAttribArray(corner);
  gl.vertexAttribPointer(corner, 3, gl.SHORT, false, 0, 0);
  fill(gl.ELEMENT_ARRAY_BUFFER, faces * 6);

  const hair = link(gl, hairShader(true), HAIR_COLOR);
  const shadow = link(gl, hairShader(false), HAIR_COLOR);
  const hairShape = gl.createVertexArray();
  gl.bindVertexArray(hairShape);
  fill(gl.ARRAY_BUFFER, strands * 2);
  const lock = gl.getAttribLocation(hair, "lock");
  gl.enableVertexAttribArray(lock);
  gl.vertexAttribIPointer(lock, 1, gl.UNSIGNED_SHORT, 0, 0);
  gl.vertexAttribDivisor(lock, 1);
  for (const [name, columns] of [
    ["offsets", 4],
    ["amounts", 2],
  ] as const) {
    for (let i = 0; i < columns; i++) {
      const column = gl.getAttribLocation(hair, name) + i;
      fill(gl.ARRAY_BUFFER, strands * 3);
      gl.enableVertexAttribArray(column);
      gl.vertexAttribPointer(column, 3, gl.BYTE, true, 0, 0);
      gl.vertexAttribDivisor(column, 1);
    }
  }

  // A texture of its own for the locks and the shadows, now and at rest.
  const textures = ["locks", "locksAtRest", "shadows", "shadowsAtRest"].map((name, unit) => {
    const texture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    if (unit >= 2) gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT24, SHADOWS.pixels, SHADOWS.pixels);
    for (const program of [solid, hair, shadow]) {
      gl.useProgram(program);
      gl.uniform1i(gl.getUniformLocation(program, name), unit);
    }
    return texture;
  });
  const lamp = lampView();
  for (const program of [solid, hair, shadow]) {
    gl.useProgram(program);
    gl.uniformMatrix4fv(gl.getUniformLocation(program, "view"), false, program === shadow ? lamp : view);
    gl.uniformMatrix4fv(gl.getUniformLocation(program, "lamp"), false, lamp);
    gl.uniform1f(gl.getUniformLocation(program, "reach"), reach);
    gl.uniform3fv(gl.getUniformLocation(program, "eye"), eye);
    gl.uniform3fv(gl.getUniformLocation(program, "tints"), tints);
  }
  gl.uniform2f(gl.getUniformLocation(shadow, "size"), SHADOWS.pixels, SHADOWS.pixels);
  const size = gl.getUniformLocation(hair, "size");
  gl.enable(gl.DEPTH_TEST);

  const place = (unit: number, places: Float32Array<ArrayBuffer>): void => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, 8, locks, 0, gl.RGBA, gl.FLOAT, places);
  };
  const drawHair = (program: WebGLProgram, count: number): void => {
    gl.useProgram(program);
    gl.bindVertexArray(hairShape);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 2 * SEGMENTS + 2, count);
  };
  const [now, atRest] = textures.slice(2).map((texture) => {
    const target = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, target);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, texture ?? null, 0);
    return target;
  });
  const throwShadow = (target: WebGLFramebuffer | undefined): void => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, target ?? null);
    gl.viewport(0, 0, SHADOWS.pixels, SHADOWS.pixels);
    gl.clear(gl.DEPTH_BUFFER_BIT);
    drawHair(shadow, strands / 2);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  };
  let isFirst = true;

  return (places) => {
    place(0, places);
    if (isFirst) {
      place(1, places);
      throwShadow(atRest);
      isFirst = false;
    }
    throwShadow(now);
    const { width, height } = gl.canvas;
    gl.viewport(0, 0, width, height);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.useProgram(solid);
    gl.bindVertexArray(solidShape);
    gl.drawElements(gl.TRIANGLES, faces * 3, gl.UNSIGNED_SHORT, 0);
    gl.useProgram(hair);
    gl.uniform2f(size, width, height);
    drawHair(hair, strands);
  };
}

/** The room as the lamp sees it. It is far away, so its rays are parallel. */
function lampView(): number[] {
  const { x, y, z } = LAMP;
  const flat = Math.hypot(x, y);
  const right = [-y / flat, x / flat, 0];
  const up = [(-x * z) / flat, (-y * z) / flat, flat];
  const [w, d] = [SHADOWS.width, SHADOWS.depth];
  return [0, 1, 2]
    .flatMap((i) => [(right[i] ?? 0) / w, (up[i] ?? 0) / w, -([x, y, z][i] ?? 0) / d, 0])
    .concat(0, 0, 0, 1);
}

/** Where a hand touches the fur, for a point of the picture from -1 to 1. Beside the creature, it is at its edge. */
function touch(x: number, y: number, { back, eye }: Header): Vector {
  const at = (row: number): number =>
    (back[row] ?? 0) * x + (back[row + 4] ?? 0) * y + (back[row + 8] ?? 0) + (back[row + 12] ?? 0);
  const from = { x: eye[0] / FUR.x, y: eye[1] / FUR.y, z: eye[2] / FUR.z };
  const to = { x: at(0) / at(3) / FUR.x, y: at(1) / at(3) / FUR.y, z: at(2) / at(3) / FUR.z };
  const way = { x: to.x - from.x, y: to.y - from.y, z: to.z - from.z };
  // The nearer point where the line of sight meets a ball of the size 1.
  const half = dot(from, way) / dot(way, way);
  const share = -half - Math.sqrt(Math.max(half ** 2 - (dot(from, from) - 1) / dot(way, way), 0));
  return {
    x: (from.x + way.x * share) * FUR.x,
    y: (from.y + way.y * share) * FUR.y,
    z: (from.z + way.z * share) * FUR.z,
  };
}

/**
 * Replaces the picture of the creature in `stage` with one that can be stroked. Rejects if the browser cannot
 * draw it, and the picture stays.
 */
export async function growFur(stage: HTMLElement): Promise<void> {
  const still = stage.querySelector("picture");
  // The picture is painted first, and the fur loads after it.
  await still?.querySelector("img")?.decode();
  await new Promise<void>((resolve) => requestAnimationFrame(() => setTimeout(resolve)));
  const canvas = document.createElement("canvas");
  canvas.className = "fur";
  const gl = canvas.getContext("webgl2", { failIfMajorPerformanceCaveat: true });
  if (!still || !gl) throw new Error("There is no WebGL here");
  const bare = new Image();
  bare.src = barePicture;
  bare.draggable = false;
  bare.alt = still.querySelector("img")?.alt ?? "";
  const [{ header, take }] = await Promise.all([readFur(), bare.decode()]);

  const numbers = new Int16Array(take(header.locks * 24));
  const place = (i: number): Vector => {
    const [x = 0, y = 0, z = 0] = Array.from(
      numbers.subarray(i * 3, i * 3 + 3),
      (v) => v / UNITS_PER_CENTIMETRE,
    );
    return { x, y, z };
  };
  const groom = new Groom(
    Array.from({ length: header.locks }, (_, i) => [0, 1, 2, 3].map((joint) => place(4 * i + joint))),
  );
  const drawHair = initDrawing(gl, header, take);
  const draw = (): void => drawHair(groom.places);

  let frame = 0;
  let drawnAt = 0;
  let slow = 0;
  let isTooSlow = false;
  const letGo = (): void => groom.stroke(null);
  const animate = (now: number): void => {
    slow = Math.max(slow + (now - drawnAt > SLOW.millis ? 1 : -1), 0);
    if (slow > SLOW.frames) isTooSlow = true;
    if (isTooSlow) letGo();
    const isMoving = groom.step((now - drawnAt) / 1000);
    drawnAt = now;
    draw();
    frame = isMoving ? requestAnimationFrame(animate) : 0;
    // The fur lies as in the picture now, so nobody sees them change places.
    if (isTooSlow && !isMoving) gl.getExtension("WEBGL_lose_context")?.loseContext();
  };
  const stroke = (event: PointerEvent): void => {
    if (isTooSlow) return;
    const box = canvas.getBoundingClientRect();
    const x = ((event.clientX - box.left) / box.width) * 2 - 1;
    const y = 1 - ((event.clientY - box.top) / box.height) * 2;
    groom.stroke(touch(x, y, header));
    if (frame !== 0) return;
    drawnAt = performance.now();
    frame = requestAnimationFrame(animate);
  };

  const fit = (): void => {
    const width = Math.min(canvas.clientWidth * Math.max(devicePixelRatio, 1.5), MAX_WIDTH);
    canvas.width = Math.round(width);
    canvas.height = Math.round((width * canvas.clientHeight) / Math.max(canvas.clientWidth, 1));
    draw();
  };
  still.replaceWith(bare);
  stage.append(canvas);
  // It also reports the first size, before the canvas is painted.
  const sizes = new ResizeObserver(fit);
  sizes.observe(canvas);

  const events = new AbortController();
  const { signal } = events;
  stage.addEventListener("pointermove", stroke, { signal });
  stage.addEventListener("pointerleave", letGo, { signal });
  canvas.addEventListener("webglcontextlost", () => {
    cancelAnimationFrame(frame);
    events.abort();
    sizes.disconnect();
    canvas.remove();
    bare.replaceWith(still);
  });
}
