/**
 * Menu shapes (1.3.9), drawn pixel by pixel with the same formulas as
 * `crates/kinodisc-render/src/shapes.rs`, so a menu looks the same in the
 * app, on a disc made from the app and on a disc made by the command line:
 * keep the two files in step (same formulas, same order).
 */
import type { ShapeItem_Serialize, ShapeKind, ShapePattern_Serialize } from "../api/bindings";

type Box2 = { x: number; y: number; w: number; h: number };
type Rgba = [number, number, number, number];

/** A shape as it may come from an older project (missing fields). */
export type AnyShape = Pick<ShapeItem_Serialize, "fill"> &
  Partial<Omit<ShapeItem_Serialize, "fill">>;

export function parseHex(value: string | null | undefined): Rgba | null {
  const hex = value?.trim().replace(/^#/, "") ?? "";
  const byte = (index: number) => parseInt(hex.slice(index, index + 2), 16);
  if (/^[0-9a-f]{3}$/i.test(hex)) {
    return [parseInt(hex[0], 16) * 17, parseInt(hex[1], 16) * 17, parseInt(hex[2], 16) * 17, 255];
  }
  if (/^[0-9a-f]{6}$/i.test(hex)) return [byte(0), byte(2), byte(4), 255];
  if (/^[0-9a-f]{8}$/i.test(hex)) return [byte(0), byte(2), byte(4), byte(6)];
  return null;
}

const clamp = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));
const remEuclid = (value: number, modulus: number) => ((value % modulus) + modulus) % modulus;

function triangleDistance(px: number, py: number, a: [number, number], b: [number, number], c: [number, number]): number {
  let best = Number.MAX_VALUE;
  for (const [start, end] of [
    [a, b],
    [b, c],
    [c, a],
  ] as const) {
    const ex = end[0] - start[0];
    const ey = end[1] - start[1];
    const wx = px - start[0];
    const wy = py - start[1];
    const t = clamp((wx * ex + wy * ey) / Math.max(ex * ex + ey * ey, 1e-6), 0, 1);
    const dx = wx - ex * t;
    const dy = wy - ey * t;
    best = Math.min(best, dx * dx + dy * dy);
  }
  const cross = (ux: number, uy: number, vx: number, vy: number) => ux * vy - uy * vx;
  const s0 = cross(b[0] - a[0], b[1] - a[1], px - a[0], py - a[1]);
  const s1 = cross(c[0] - b[0], c[1] - b[1], px - b[0], py - b[1]);
  const s2 = cross(a[0] - c[0], a[1] - c[1], px - c[0], py - c[1]);
  const inside = (s0 >= 0 && s1 >= 0 && s2 >= 0) || (s0 <= 0 && s1 <= 0 && s2 <= 0);
  const distance = Math.sqrt(best);
  return inside ? -distance : distance;
}

/** Signed distance to the outline (negative inside). */
export function shapeDistance(kind: ShapeKind, radius: number, area: Box2, px: number, py: number): number {
  const cx = area.x + area.w / 2;
  const cy = area.y + area.h / 2;
  if (kind === "ellipse") {
    const rx = Math.max(area.w / 2, 0.5);
    const ry = Math.max(area.h / 2, 0.5);
    const k = Math.sqrt(((px - cx) / rx) ** 2 + ((py - cy) / ry) ** 2);
    return (k - 1) * Math.min(rx, ry);
  }
  if (kind === "triangleDown") {
    return triangleDistance(px, py, [area.x, area.y], [area.x + area.w, area.y], [cx, area.y + area.h]);
  }
  if (kind === "triangleUp") {
    return triangleDistance(px, py, [area.x, area.y + area.h], [cx, area.y], [area.x + area.w, area.y + area.h]);
  }
  const r = Math.max(0, Math.min(radius, area.w / 2, area.h / 2));
  const qx = Math.abs(px - cx) - (area.w / 2 - r);
  const qy = Math.abs(py - cy) - (area.h / 2 - r);
  const outside = Math.sqrt(Math.max(qx, 0) ** 2 + Math.max(qy, 0) ** 2);
  return outside + Math.min(Math.max(qx, qy), 0) - r;
}

function along(kind: ShapeKind, area: Box2, px: number, py: number): number {
  if (kind === "ellipse") {
    const rx = area.w / 2;
    const ry = area.h / 2;
    return Math.atan2((py - area.y - ry) * rx, (px - area.x - rx) * ry) * ((rx + ry) / 2);
  }
  return px - area.x + (py - area.y);
}

function lerp(a: Rgba, b: Rgba, t: number): Rgba {
  return [0, 1, 2, 3].map((index) => clamp(Math.round(a[index] + (b[index] - a[index]) * t), 0, 255)) as Rgba;
}

/** `top` over `bottom` with `alpha` (0..1) of `top`. */
function over(bottom: Rgba, top: Rgba, alpha: number): Rgba {
  const a = (top[3] / 255) * clamp(alpha, 0, 1);
  const b = bottom[3] / 255;
  const out = a + b * (1 - a);
  if (out <= 0) return [0, 0, 0, 0];
  const result: Rgba = [0, 0, 0, Math.round(clamp(out * 255, 0, 255))];
  for (let channel = 0; channel < 3; channel += 1) {
    result[channel] = clamp(Math.round((top[channel] * a + bottom[channel] * b * (1 - a)) / out), 0, 255);
  }
  return result;
}

function patternAt(pattern: ShapePattern_Serialize, area: Box2, px: number, py: number): [Rgba, number] | null {
  const color = parseHex(pattern.color);
  if (!color) return null;
  const opacity = pattern.opacity ?? 1;
  if (pattern.kind === "stripes") {
    const period = Math.max(1, pattern.period ?? 1);
    const u = pattern.vertical ? px - area.x : py - area.y;
    let strength: number;
    if (pattern.soft) {
      strength = 0.5 - 0.5 * Math.cos((2 * Math.PI * u) / period);
    } else {
      const phase = remEuclid(u, period);
      strength = clamp((pattern.width ?? 0) - phase + 0.5, 0, 1) * clamp(phase + 0.5, 0, 1);
    }
    return [color, strength * opacity];
  }
  const spacing = Math.max(2, pattern.spacing ?? 2);
  const row = Math.floor((py - area.y) / spacing);
  const shift = remEuclid(row, 2) >= 1 ? spacing / 2 : 0;
  const lx = remEuclid(px - area.x - shift, spacing) - spacing / 2;
  const ly = remEuclid(py - area.y, spacing) - spacing / 2;
  const d = Math.sqrt(lx * lx + ly * ly) - (pattern.radius ?? 0);
  return [color, clamp(0.5 - d, 0, 1) * opacity];
}

/**
 * Draws the shape into a new transparent canvas; the shape's box starts at
 * (`pad`, `pad`), so the caller draws the canvas at (x - pad, y - pad).
 */
export function renderShape(shape: AnyShape, width: number, height: number): { canvas: HTMLCanvasElement; pad: number } | null {
  const opacity = clamp(shape.opacity ?? 1, 0, 1);
  if (opacity <= 0 || width <= 0 || height <= 0) return null;
  const kind = shape.outline ?? "rect";
  const radius = shape.radius ?? 0;
  const fill = parseHex(shape.fill);
  const fillTo = parseHex(shape.fillTo ?? null);
  const strokeWidth = shape.strokeWidth ?? 0;
  const stroke = strokeWidth > 0 ? parseHex(shape.stroke ?? null) : null;
  const half = strokeWidth / 2;
  const shadow = shape.shadow ? parseHex(shape.shadow.color) : null;
  let pad = half + 1;
  if (shape.shadow && shadow) {
    pad = Math.max(pad, Math.max(Math.abs(shape.shadow.dx ?? 0), Math.abs(shape.shadow.dy ?? 0)) + (shape.shadow.blur ?? 0) + 1);
  }
  pad = Math.ceil(pad);
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(width + pad * 2);
  canvas.height = Math.ceil(height + pad * 2);
  const context = canvas.getContext("2d");
  if (!context) return null;
  const image = context.createImageData(canvas.width, canvas.height);
  const data = image.data;
  const area: Box2 = { x: pad, y: pad, w: width, h: height };
  const angle = ((shape.gradientAngle ?? 0) * Math.PI) / 180;
  const dirX = Math.sin(angle);
  const dirY = Math.cos(angle);
  const span = Math.max(1, area.w * Math.abs(dirX) + area.h * Math.abs(dirY));
  const cx = area.x + area.w / 2;
  const cy = area.y + area.h / 2;
  const dash = shape.dash ?? 0;
  for (let py = 0; py < canvas.height; py += 1) {
    for (let px = 0; px < canvas.width; px += 1) {
      const fx = px + 0.5;
      const fy = py + 0.5;
      let pixel: Rgba = [0, 0, 0, 0];
      if (shadow && shape.shadow) {
        const d = shapeDistance(kind, radius, area, fx - (shape.shadow.dx ?? 0), fy - (shape.shadow.dy ?? 0));
        const coverage = clamp(0.5 - d / Math.max(shape.shadow.blur ?? 0, 1), 0, 1);
        if (coverage > 0) pixel = over(pixel, shadow, coverage * clamp(shape.shadow.opacity ?? 0, 0, 1) * opacity);
      }
      const d = shapeDistance(kind, radius, area, fx, fy);
      const inside = clamp(0.5 - d, 0, 1);
      if (inside > 0 && fill) {
        let color = fillTo
          ? lerp(fill, fillTo, clamp(((fx - cx) * dirX + (fy - cy) * dirY) / span + 0.5, 0, 1))
          : fill;
        const texture = shape.pattern ? patternAt(shape.pattern as ShapePattern_Serialize, area, fx, fy) : null;
        if (texture) color = over(color, texture[0], texture[1]);
        pixel = over(pixel, color, inside * opacity);
      }
      if (stroke) {
        const coverage = clamp(half + 0.5 - Math.abs(d), 0, 1);
        const on = dash <= 0 || remEuclid(along(kind, area, fx, fy), dash * 2) < dash;
        if (coverage > 0 && on) pixel = over(pixel, stroke, coverage * opacity);
      }
      const offset = (py * canvas.width + px) * 4;
      data[offset] = pixel[0];
      data[offset + 1] = pixel[1];
      data[offset + 2] = pixel[2];
      data[offset + 3] = pixel[3];
    }
  }
  context.putImageData(image, 0, 0);
  return { canvas, pad };
}

/** Draws the shape onto `context` at `rect` (canvas pixels). */
export function drawShape(context: CanvasRenderingContext2D, shape: AnyShape, rect: Box2): void {
  const drawn = renderShape(shape, rect.w, rect.h);
  if (!drawn) return;
  context.drawImage(drawn.canvas, rect.x - drawn.pad, rect.y - drawn.pad);
}
