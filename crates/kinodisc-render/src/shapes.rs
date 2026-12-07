//! Menu shapes (1.3.9): rectangles with rounded corners, ellipses and
//! pennant triangles, with a linear gradient, a texture (curtain folds,
//! stripes, ruled lines, dots), a dashed or solid outline, a soft shadow and
//! an opacity. Every pixel is worked out from its distance to the outline,
//! so `apps/desktop/src/lib/editor/shapes.ts` draws the same picture in the
//! app: keep the two in step (same formulas, same order).

use image::{Rgba, RgbaImage};
use kinodisc_domain::{ShapeItem, ShapeKind, ShapePattern};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Signed distance from (`px`, `py`) to the outline (negative inside).
pub(crate) fn distance(kind: ShapeKind, radius: f32, area: Box2, px: f32, py: f32) -> f32 {
    let cx = area.x + area.w / 2.0;
    let cy = area.y + area.h / 2.0;
    match kind {
        ShapeKind::Rect => {
            let radius = radius.min(area.w / 2.0).min(area.h / 2.0).max(0.0);
            let qx = (px - cx).abs() - (area.w / 2.0 - radius);
            let qy = (py - cy).abs() - (area.h / 2.0 - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            outside + qx.max(qy).min(0.0) - radius
        }
        ShapeKind::Ellipse => {
            let rx = (area.w / 2.0).max(0.5);
            let ry = (area.h / 2.0).max(0.5);
            let k = (((px - cx) / rx).powi(2) + ((py - cy) / ry).powi(2)).sqrt();
            (k - 1.0) * rx.min(ry)
        }
        ShapeKind::TriangleDown | ShapeKind::TriangleUp => {
            let (a, b, c) = if kind == ShapeKind::TriangleDown {
                (
                    (area.x, area.y),
                    (area.x + area.w, area.y),
                    (cx, area.y + area.h),
                )
            } else {
                (
                    (area.x, area.y + area.h),
                    (cx, area.y),
                    (area.x + area.w, area.y + area.h),
                )
            };
            triangle_distance((px, py), a, b, c)
        }
    }
}

/// Exact signed distance to a triangle (negative inside).
fn triangle_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    let sub = |u: (f32, f32), v: (f32, f32)| (u.0 - v.0, u.1 - v.1);
    let dot = |u: (f32, f32), v: (f32, f32)| u.0 * v.0 + u.1 * v.1;
    let edges = [(a, b), (b, c), (c, a)];
    let mut best = f32::MAX;
    for (start, end) in edges {
        let e = sub(end, start);
        let w = sub(p, start);
        let t = (dot(w, e) / dot(e, e).max(1e-6)).clamp(0.0, 1.0);
        let d = sub(w, (e.0 * t, e.1 * t));
        best = best.min(dot(d, d));
    }
    let cross = |u: (f32, f32), v: (f32, f32)| u.0 * v.1 - u.1 * v.0;
    let s0 = cross(sub(b, a), sub(p, a));
    let s1 = cross(sub(c, b), sub(p, b));
    let s2 = cross(sub(a, c), sub(p, c));
    let inside = (s0 >= 0.0 && s1 >= 0.0 && s2 >= 0.0) || (s0 <= 0.0 && s1 <= 0.0 && s2 <= 0.0);
    let d = best.sqrt();
    if inside {
        -d
    } else {
        d
    }
}

/// Position along the outline, for dashes.
fn along(kind: ShapeKind, area: Box2, px: f32, py: f32) -> f32 {
    match kind {
        ShapeKind::Ellipse => {
            let rx = area.w / 2.0;
            let ry = area.h / 2.0;
            let angle = ((py - area.y - ry) * rx).atan2((px - area.x - rx) * ry);
            angle * (rx + ry) / 2.0
        }
        _ => (px - area.x) + (py - area.y),
    }
}

fn lerp(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let mut out = [0u8; 4];
    for channel in 0..4 {
        let value = f32::from(a[channel]) + (f32::from(b[channel]) - f32::from(a[channel])) * t;
        out[channel] = value.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// `top` over `bottom` with `alpha` (0..1) of `top`.
fn over(bottom: [u8; 4], top: [u8; 4], alpha: f32) -> [u8; 4] {
    let a = (f32::from(top[3]) / 255.0) * alpha.clamp(0.0, 1.0);
    let b = f32::from(bottom[3]) / 255.0;
    let out = a + b * (1.0 - a);
    if out <= 0.0 {
        return [0, 0, 0, 0];
    }
    let mut result = [0u8; 4];
    for channel in 0..3 {
        let value =
            (f32::from(top[channel]) * a + f32::from(bottom[channel]) * b * (1.0 - a)) / out;
        result[channel] = value.round().clamp(0.0, 255.0) as u8;
    }
    result[3] = (out * 255.0).round().clamp(0.0, 255.0) as u8;
    result
}

fn blend(pixel: &mut Rgba<u8>, color: [u8; 4], coverage: f32) {
    let mixed = over([pixel[0], pixel[1], pixel[2], pixel[3]], color, coverage);
    *pixel = Rgba(mixed);
}

/// The texture's colour and strength at a pixel (0: none).
fn pattern_at(pattern: &ShapePattern, area: Box2, px: f32, py: f32) -> Option<([u8; 4], f32)> {
    match pattern {
        ShapePattern::Stripes {
            color,
            period,
            width,
            vertical,
            soft,
            opacity,
        } => {
            let color = crate::compose::parse_hex(color)?;
            let period = period.max(1.0);
            let u = if *vertical { px - area.x } else { py - area.y };
            let strength = if *soft {
                0.5 - 0.5 * (std::f32::consts::TAU * u / period).cos()
            } else {
                let phase = u.rem_euclid(period);
                ((width - phase + 0.5).clamp(0.0, 1.0)) * ((phase + 0.5).clamp(0.0, 1.0))
            };
            Some((color, strength * opacity))
        }
        ShapePattern::Dots {
            color,
            spacing,
            radius,
            opacity,
        } => {
            let color = crate::compose::parse_hex(color)?;
            let spacing = spacing.max(2.0);
            let row = ((py - area.y) / spacing).floor();
            let shift = if row.rem_euclid(2.0) >= 1.0 {
                spacing / 2.0
            } else {
                0.0
            };
            let lx = (px - area.x - shift).rem_euclid(spacing) - spacing / 2.0;
            let ly = (py - area.y).rem_euclid(spacing) - spacing / 2.0;
            let d = (lx * lx + ly * ly).sqrt() - radius;
            Some((color, (0.5 - d).clamp(0.0, 1.0) * opacity))
        }
    }
}

/// Draws `shape` (already in canvas pixels: `area`) onto `canvas`.
pub(crate) fn draw_shape(canvas: &mut RgbaImage, shape: &ShapeItem, area: Box2) {
    let opacity = shape.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    let fill = crate::compose::parse_hex(&shape.fill);
    let fill_to = shape.fill_to.as_deref().and_then(crate::compose::parse_hex);
    let stroke = shape
        .stroke
        .as_deref()
        .and_then(crate::compose::parse_hex)
        .filter(|_| shape.stroke_width > 0.0);
    let half = shape.stroke_width / 2.0;
    let shadow = shape
        .shadow
        .as_ref()
        .and_then(|shadow| crate::compose::parse_hex(&shadow.color).map(|color| (color, shadow)));
    let mut pad = half + 1.0;
    if let Some((_, shadow)) = shadow {
        pad = pad.max(shadow.dx.abs().max(shadow.dy.abs()) + shadow.blur + 1.0);
    }
    let x0 = (area.x - pad).floor().max(0.0) as u32;
    let y0 = (area.y - pad).floor().max(0.0) as u32;
    let x1 = ((area.x + area.w + pad).ceil().max(0.0) as u32).min(canvas.width());
    let y1 = ((area.y + area.h + pad).ceil().max(0.0) as u32).min(canvas.height());
    let angle = shape.gradient_angle.to_radians();
    let (dir_x, dir_y) = (angle.sin(), angle.cos());
    let span = (area.w * dir_x.abs() + area.h * dir_y.abs()).max(1.0);
    let cx = area.x + area.w / 2.0;
    let cy = area.y + area.h / 2.0;
    for py in y0..y1 {
        for px in x0..x1 {
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            let pixel = canvas.get_pixel_mut(px, py);
            if let Some((color, shadow)) = shadow {
                let d = distance(
                    shape.outline,
                    shape.radius,
                    area,
                    fx - shadow.dx,
                    fy - shadow.dy,
                );
                let coverage = (0.5 - d / shadow.blur.max(1.0)).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    blend(
                        pixel,
                        color,
                        coverage * shadow.opacity.clamp(0.0, 1.0) * opacity,
                    );
                }
            }
            let d = distance(shape.outline, shape.radius, area, fx, fy);
            let inside = (0.5 - d).clamp(0.0, 1.0);
            if inside > 0.0 {
                if let Some(fill) = fill {
                    let mut color = match fill_to {
                        Some(end) => {
                            let t = ((fx - cx) * dir_x + (fy - cy) * dir_y) / span + 0.5;
                            lerp(fill, end, t.clamp(0.0, 1.0))
                        }
                        None => fill,
                    };
                    if let Some((texture, strength)) = shape
                        .pattern
                        .as_ref()
                        .and_then(|pattern| pattern_at(pattern, area, fx, fy))
                    {
                        color = over(color, texture, strength);
                    }
                    blend(pixel, color, inside * opacity);
                }
            }
            if let Some(stroke) = stroke {
                let coverage = (half + 0.5 - d.abs()).clamp(0.0, 1.0);
                let on = shape.dash <= 0.0
                    || along(shape.outline, area, fx, fy).rem_euclid(shape.dash * 2.0) < shape.dash;
                if coverage > 0.0 && on {
                    blend(pixel, stroke, coverage * opacity);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinodisc_domain::{LogicalRect, ShapeShadow};

    fn canvas() -> RgbaImage {
        RgbaImage::from_pixel(100, 60, Rgba([0, 0, 0, 255]))
    }

    fn at(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        image.get_pixel(x, y).0
    }

    #[test]
    fn an_ellipse_fills_its_middle_and_leaves_its_corners() {
        let mut image = canvas();
        let shape = ShapeItem {
            outline: ShapeKind::Ellipse,
            ..ShapeItem::rect("e", LogicalRect::new(10.0, 10.0, 80.0, 40.0), "#ffffff")
        };
        draw_shape(
            &mut image,
            &shape,
            Box2 {
                x: 10.0,
                y: 10.0,
                w: 80.0,
                h: 40.0,
            },
        );
        assert_eq!(at(&image, 50, 30), [255, 255, 255, 255]);
        assert_eq!(at(&image, 11, 11), [0, 0, 0, 255]);
    }

    #[test]
    fn a_pennant_points_down() {
        let mut image = canvas();
        let shape = ShapeItem {
            outline: ShapeKind::TriangleDown,
            ..ShapeItem::rect("t", LogicalRect::new(0.0, 0.0, 60.0, 60.0), "#ff0000")
        };
        draw_shape(
            &mut image,
            &shape,
            Box2 {
                x: 0.0,
                y: 0.0,
                w: 60.0,
                h: 60.0,
            },
        );
        assert_eq!(at(&image, 30, 5), [255, 0, 0, 255]);
        assert_eq!(at(&image, 30, 55), [255, 0, 0, 255]);
        assert_eq!(at(&image, 5, 55), [0, 0, 0, 255]);
    }

    #[test]
    fn a_gradient_runs_from_fill_to_fill_to() {
        let mut image = canvas();
        let shape = ShapeItem {
            fill_to: Some("#ffffff".into()),
            gradient_angle: 90.0,
            ..ShapeItem::rect("g", LogicalRect::new(0.0, 0.0, 100.0, 60.0), "#000000")
        };
        draw_shape(
            &mut image,
            &shape,
            Box2 {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 60.0,
            },
        );
        let left = at(&image, 0, 30)[0];
        let middle = at(&image, 50, 30)[0];
        let right = at(&image, 99, 30)[0];
        assert!(
            left < 5 && right > 250 && (120..=135).contains(&middle),
            "{left} {middle} {right}"
        );
    }

    #[test]
    fn soft_stripes_shade_like_folds_and_dots_repeat() {
        let mut image = canvas();
        let shape = ShapeItem {
            pattern: Some(ShapePattern::Stripes {
                color: "#ffffff".into(),
                period: 20.0,
                width: 0.0,
                vertical: true,
                soft: true,
                opacity: 1.0,
            }),
            ..ShapeItem::rect("s", LogicalRect::new(0.0, 0.0, 100.0, 60.0), "#000000")
        };
        draw_shape(
            &mut image,
            &shape,
            Box2 {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 60.0,
            },
        );
        // Dark at the fold line, light half a period later.
        assert!(at(&image, 0, 10)[0] < 10);
        assert!(at(&image, 10, 10)[0] > 245);
        let mut dots = canvas();
        let shape = ShapeItem {
            pattern: Some(ShapePattern::Dots {
                color: "#ffffff".into(),
                spacing: 10.0,
                radius: 2.0,
                opacity: 1.0,
            }),
            ..ShapeItem::rect("d", LogicalRect::new(0.0, 0.0, 100.0, 60.0), "#000000")
        };
        draw_shape(
            &mut dots,
            &shape,
            Box2 {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 60.0,
            },
        );
        assert_eq!(at(&dots, 5, 5)[0], 255);
        assert_eq!(at(&dots, 0, 0)[0], 0);
    }

    #[test]
    fn a_shadow_falls_outside_the_shape_and_dashes_have_gaps() {
        let mut image = RgbaImage::from_pixel(100, 60, Rgba([255, 255, 255, 255]));
        let shape = ShapeItem {
            shadow: Some(ShapeShadow {
                color: "#000000".into(),
                opacity: 1.0,
                blur: 4.0,
                dx: 6.0,
                dy: 6.0,
            }),
            ..ShapeItem::rect("w", LogicalRect::new(10.0, 10.0, 40.0, 30.0), "#ff0000")
        };
        draw_shape(
            &mut image,
            &shape,
            Box2 {
                x: 10.0,
                y: 10.0,
                w: 40.0,
                h: 30.0,
            },
        );
        assert_eq!(at(&image, 30, 25), [255, 0, 0, 255]);
        assert!(at(&image, 52, 44)[0] < 128, "{:?}", at(&image, 52, 44));
        assert_eq!(at(&image, 80, 5), [255, 255, 255, 255]);
        let mut dashed = RgbaImage::from_pixel(100, 60, Rgba([0, 0, 0, 255]));
        let shape = ShapeItem {
            fill: "#00000000".into(),
            stroke: Some("#ffffff".into()),
            stroke_width: 2.0,
            dash: 5.0,
            ..ShapeItem::rect("l", LogicalRect::new(10.0, 10.0, 80.0, 40.0), "#00000000")
        };
        draw_shape(
            &mut dashed,
            &shape,
            Box2 {
                x: 10.0,
                y: 10.0,
                w: 80.0,
                h: 40.0,
            },
        );
        let row: Vec<u8> = (10..90).map(|x| at(&dashed, x, 10)[0]).collect();
        assert!(row.iter().any(|v| *v > 200) && row.iter().any(|v| *v < 50));
    }
}
