//! The 1.3.9 redesign of the eighteen older menu templates. Like the
//! occasion templates, each one borrows a real object (a cinema ticket, a TV
//! guide, a teletext page, a chalkboard…) instead of the dark rounded cards
//! of before (the owner's rule: nothing that «parece IA»).
//!
//! Every piece is a `tpl:decor-x*` shape item, so the editor, the app's
//! discs and the command line's discs draw the same thing (shapes.rs and
//! shapes.ts). Sizes are in units of 1/480 of the canvas height; a circle is
//! made round on screen whatever the pixel shape of the disc.

use kinodisc_domain::{
    AspectRatio, CanvasSpec, LogicalRect, ShapeItem, ShapeKind, ShapePattern, ShapeShadow,
};

/// One redesigned look. The colours of the text and of the cards are in
/// the template (templates.rs); these are the objects around them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Design {
    /// Cinema tickets, the title on a letter board.
    Tickets,
    /// A TV guide page: black masthead, newsprint, column rules.
    TvGuide,
    /// A book's table of contents: double rules, a ribbon, dot leaders.
    BookContents,
    /// A teletext page: coloured blocks and the four coloured keys.
    Teletext,
    /// A Swiss poster: a big red circle and black rules.
    Swiss,
    /// An open envelope with the letter and a wax seal.
    Envelope,
    /// Sprinkles on butter yellow; photos with a shadow.
    Sprinkles,
    /// A map with meridians, a compass and luggage tags.
    LuggageMap,
    /// A football pitch and a scoreboard.
    Pitch,
    /// Sky, sun, sea and sand.
    Beach,
    /// A silent-film intertitle: double frame, grain, scratches.
    Intertitle,
    /// A field notebook: kraft paper, sprigs, taped photos.
    Herbarium,
    /// A newspaper page: rules and columns of text at the sides.
    Newspaper,
    /// A chalkboard with a wooden frame and chalk boxes.
    Chalkboard,
    /// Art deco: gold frames and ornaments on black.
    ArtDeco,
    /// A cassette label: colour stripes and ruled lines.
    CassetteLabel,
    /// A library index card: red rule, blue lines, a punched hole.
    IndexCard,
    /// A station departures board: amber letters, split flaps.
    Departures,
}

const CLEAR: &str = "#00000000";

struct Pen {
    out: Vec<ShapeItem>,
    /// Pixels per unit (1 at 480 lines).
    u: f64,
    /// Stored width of one on-screen pixel of height: a circle `d` tall is
    /// `d * round` wide.
    round: f64,
}

impl Pen {
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: &str) -> &mut ShapeItem {
        let index = self.out.len();
        self.out.push(ShapeItem::rect(
            format!("tpl:decor-x{index}"),
            LogicalRect::new(x.round(), y.round(), w.round().max(1.0), h.round().max(1.0)),
            fill,
        ));
        let last = self.out.len() - 1;
        &mut self.out[last]
    }

    /// A circle `d` tall, round on screen, centred on (`cx`, `cy`).
    fn circle(&mut self, cx: f64, cy: f64, d: f64, fill: &str) -> &mut ShapeItem {
        let w = d * self.round;
        let shape = self.rect(cx - w / 2.0, cy - d / 2.0, w, d, fill);
        shape.outline = ShapeKind::Ellipse;
        shape
    }

    /// An outline only (no fill).
    fn frame(&mut self, x: f64, y: f64, w: f64, h: f64, color: &str, width: f64) -> &mut ShapeItem {
        let u = self.u;
        let shape = self.rect(x, y, w, h, CLEAR);
        shape.stroke = Some(color.to_string());
        shape.stroke_width = (width * u) as f32;
        shape
    }
}

fn shadow(opacity: f32, blur: f64, dx: f64, dy: f64, u: f64) -> Option<ShapeShadow> {
    Some(ShapeShadow {
        color: "#000000".into(),
        opacity,
        blur: (blur * u) as f32,
        dx: (dx * u) as f32,
        dy: (dy * u) as f32,
    })
}

fn stripes(
    color: &str,
    period: f64,
    width: f64,
    vertical: bool,
    soft: bool,
    opacity: f32,
    u: f64,
) -> Option<ShapePattern> {
    Some(ShapePattern::Stripes {
        color: color.to_string(),
        period: (period * u) as f32,
        width: (width * u) as f32,
        vertical,
        soft,
        opacity,
    })
}

fn dots(color: &str, spacing: f64, radius: f64, opacity: f32, u: f64) -> Option<ShapePattern> {
    Some(ShapePattern::Dots {
        color: color.to_string(),
        spacing: (spacing * u) as f32,
        radius: (radius * u) as f32,
        opacity,
    })
}

/// The smallest rectangle around every cell: (x0, y0, x1, y1).
fn bounds(cells: &[LogicalRect]) -> Option<(f64, f64, f64, f64)> {
    let first = cells.first()?;
    let mut out = (first.x, first.y, first.x + first.w, first.y + first.h);
    for cell in cells {
        out.0 = out.0.min(cell.x);
        out.1 = out.1.min(cell.y);
        out.2 = out.2.max(cell.x + cell.w);
        out.3 = out.3.max(cell.y + cell.h);
    }
    Some(out)
}

/// The rows of the grid: (top, height) of each, in order.
fn rows(cells: &[LogicalRect]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for cell in cells {
        if !out.iter().any(|(y, _)| (y - cell.y).abs() < 0.5) {
            out.push((cell.y, cell.h));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// A fixed pseudo-random sequence in 0..1 (the same page every time).
fn scatter(seed: u32, count: usize) -> Vec<f64> {
    let mut state = seed.wrapping_mul(2_654_435_761).max(1);
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            f64::from(state % 10_000) / 10_000.0
        })
        .collect()
}

/// The shapes of `design` for a page of `canvas` whose episode buttons sit
/// in `cells`.
pub(crate) fn draw(design: Design, canvas: CanvasSpec, cells: &[LogicalRect]) -> Vec<ShapeItem> {
    let w = f64::from(canvas.width);
    let h = f64::from(canvas.height);
    let shown = match canvas.aspect {
        AspectRatio::SixteenNine => 16.0 / 9.0,
        AspectRatio::FourThree => 4.0 / 3.0,
    };
    let mut p = Pen {
        out: Vec::new(),
        u: (h / 480.0).max(1.0),
        round: (w / h) / shown,
    };
    let u = p.u;
    match design {
        Design::Tickets => {
            let nav_h = crate::templates::NAV_HEIGHT * crate::templates::nav_scale(canvas);
            let nav_top = h - crate::templates::nav_bottom_inset(canvas) - nav_h;
            p.rect(0.0, 0.0, w, h, CLEAR).pattern = dots("#3A2722", 14.0, 1.6, 0.9, u);
            for (x, y, bw, bh) in [
                (w * 0.22, 10.0 * u, w * 0.56, 48.0 * u),
                // Behind the page buttons, wherever they sit on this canvas.
                (w * 0.04, nav_top - 6.0 * u, w * 0.92, nav_h + 12.0 * u),
            ] {
                let board = p.rect(x, y, bw, bh, "#EFE8DA");
                board.pattern = stripes("#D6CCB8", 6.0, 1.5, false, false, 1.0, u);
                board.shadow = shadow(0.5, 6.0, 0.0, 3.0, u);
            }
            for cell in cells {
                let (px, py) = (12.0 * u, 8.0 * u);
                let (x, y, tw, th) = (
                    cell.x - px,
                    cell.y - py,
                    cell.w + px * 2.0,
                    cell.h + py * 2.0,
                );
                p.rect(x, y, tw, th, "#E8D6AE").shadow = shadow(0.45, 6.0, 0.0, 3.0, u);
                let border = p.frame(
                    x + 4.0 * u,
                    y + 4.0 * u,
                    tw - 8.0 * u,
                    th - 8.0 * u,
                    "#B08A5A",
                    1.0,
                );
                border.dash = (4.0 * u) as f32;
                for nx in [x, x + tw] {
                    p.circle(nx, y + th / 2.0, 16.0 * u, "#2A1B17");
                }
            }
        }
        Design::TvGuide => {
            p.rect(0.0, 0.0, w, 64.0 * u, "#161616");
            p.rect(0.0, 64.0 * u, w, 6.0 * u, "#E4572E");
            if let Some((x0, y0, x1, y1)) = bounds(cells) {
                for cell in cells {
                    let right = cell.x + cell.w;
                    if right + 1.0 < x1 {
                        let gap_mid = right
                            + (cells
                                .iter()
                                .map(|c| c.x)
                                .filter(|cx| *cx > right)
                                .fold(x1, f64::min)
                                - right)
                                / 2.0;
                        p.rect(gap_mid, cell.y, 1.0 * u, cell.h, "#161616").opacity = 0.35;
                    }
                }
                let row_list = rows(cells);
                for pair in row_list.windows(2) {
                    let mid = (pair[0].0 + pair[0].1 + pair[1].0) / 2.0;
                    p.rect(x0, mid, x1 - x0, 1.0 * u, "#161616").opacity = 0.35;
                }
                p.rect(x0, y1 + 8.0 * u, x1 - x0, 2.0 * u, "#161616");
                p.rect(x0, y0 - 10.0 * u, x1 - x0, 1.0 * u, "#161616");
            }
        }
        Design::BookContents => {
            let (x0, x1) = (w * 0.12, w * 0.88);
            p.rect(x0, 62.0 * u, x1 - x0, 3.0 * u, "#2B2520");
            p.rect(x0, 68.0 * u, x1 - x0, 1.0 * u, "#2B2520");
            let ribbon = (14.0 * u).round();
            let ribbon_h = h * 0.55;
            p.rect(w * 0.07, 0.0, ribbon, ribbon_h, "#8C2F1B").shadow =
                shadow(0.2, 3.0, 1.0, 1.0, u);
            p.rect(w * 0.07, ribbon_h - 10.0 * u, ribbon, 10.0 * u, "#F3EDE0")
                .outline = ShapeKind::TriangleUp;
            for cell in cells {
                p.rect(cell.x, cell.y + cell.h - 3.0 * u, cell.w, 3.0 * u, CLEAR)
                    .pattern = dots("#9C8E78", 6.0, 0.9, 1.0, u);
            }
            if let Some((_, _, _, y1)) = bounds(cells) {
                p.rect(x0, y1 + 12.0 * u, x1 - x0, 1.0 * u, "#2B2520");
                p.rect(x0, y1 + 16.0 * u, x1 - x0, 3.0 * u, "#2B2520");
            }
        }
        Design::Teletext => {
            p.rect(0.0, 0.0, w, h, CLEAR).pattern =
                stripes("#FFFFFF", 4.0, 1.0, false, false, 0.05, u);
            p.rect(0.0, 14.0 * u, w, 44.0 * u, "#0000CC");
            let blocks = [
                "#FF0000", "#FFFF00", "#00FF00", "#00FFFF", "#FF00FF", "#0000FF",
            ];
            let step = w / 12.0;
            for index in 0..12 {
                p.rect(
                    step * index as f64,
                    62.0 * u,
                    step,
                    8.0 * u,
                    blocks[index % blocks.len()],
                );
            }
            let keys = ["#FF0000", "#00FF00", "#FFFF00", "#00FFFF"];
            for (index, cell) in cells.iter().enumerate() {
                let side = 14.0 * u;
                p.rect(
                    cell.x + 6.0 * u,
                    cell.y + cell.h / 2.0 - side / 2.0,
                    side * p.round,
                    side,
                    keys[index % keys.len()],
                );
            }
            for (index, key) in keys.iter().enumerate() {
                p.rect(w / 4.0 * index as f64, h - 16.0 * u, w / 4.0, 10.0 * u, key);
            }
        }
        Design::Swiss => {
            p.circle(w * 0.86, h * 0.02, h * 0.7, "#D7261E");
            p.rect(0.0, h - 96.0 * u, w * 0.05, 96.0 * u, "#111111");
            for cell in cells {
                // Just above the label (centred in its cell).
                p.rect(
                    cell.x,
                    cell.y + cell.h / 2.0 - 18.0 * u,
                    cell.w,
                    3.0 * u,
                    "#111111",
                );
            }
        }
        Design::Envelope => {
            let flap = p.rect(0.0, 0.0, w, h * 0.42, "#DDBFB2");
            flap.outline = ShapeKind::TriangleDown;
            flap.shadow = shadow(0.15, 6.0, 0.0, 3.0, u);
            if let Some((x0, y0, x1, y1)) = bounds(cells) {
                let (px, py) = (24.0 * u, 16.0 * u);
                p.rect(
                    x0 - px,
                    y0 - py,
                    x1 - x0 + px * 2.0,
                    y1 - y0 + py * 2.0,
                    "#FBF7F2",
                )
                .shadow = shadow(0.25, 10.0, 0.0, 4.0, u);
                let seal_y = y1 + py;
                let seal = p.circle(w / 2.0, seal_y, 40.0 * u, "#9E2B25");
                seal.fill_to = Some("#741C17".into());
                seal.gradient_angle = 135.0;
                seal.shadow = shadow(0.35, 3.0, 1.0, 2.0, u);
                let ring = p.circle(w / 2.0, seal_y, 28.0 * u, CLEAR);
                ring.stroke = Some("#C9665E".into());
                ring.stroke_width = (1.5 * u) as f32;
            }
            for cell in cells {
                p.rect(cell.x, cell.y + cell.h + 2.0 * u, cell.w, 2.0 * u, CLEAR)
                    .pattern = dots("#D7C2B5", 6.0, 0.9, 1.0, u);
            }
        }
        Design::Sprinkles => {
            let colors = ["#E63946", "#2A9D8F", "#F4A261", "#7B5EA7", "#FFFFFF"];
            let spots = scatter(7, 160);
            for (index, pair) in spots.chunks(2).enumerate() {
                let (x, y) = (pair[0] * w, pair[1] * h);
                // Keep the title readable.
                if y < 64.0 * u && x > w * 0.22 && x < w * 0.78 {
                    continue;
                }
                let (sw, sh) = if index % 2 == 0 {
                    (12.0, 4.0)
                } else {
                    (4.0, 12.0)
                };
                let sprinkle = p.rect(x, y, sw * u * p.round, sh * u, colors[index % colors.len()]);
                sprinkle.radius = (2.0 * u) as f32;
            }
            for cell in cells {
                p.rect(cell.x, cell.y, cell.w, cell.h, "#FFFFFF").shadow =
                    shadow(0.22, 8.0, 0.0, 3.0, u);
            }
        }
        Design::LuggageMap => {
            p.rect(0.0, 0.0, w, h, CLEAR).pattern =
                stripes("#FFFFFF", 48.0, 1.0, false, false, 0.4, u);
            p.rect(0.0, 0.0, w, h, CLEAR).pattern =
                stripes("#FFFFFF", 48.0, 1.0, true, false, 0.4, u);
            for (x, y, lw, lh) in [
                (-0.08, 0.5, 0.32, 0.7),
                (0.78, -0.15, 0.35, 0.5),
                (0.55, 0.82, 0.5, 0.35),
            ] {
                let land = p.rect(w * x, h * y, w * lw, h * lh, "#E8DDB8");
                land.outline = ShapeKind::Ellipse;
                land.stroke = Some("#C9B98A".into());
                land.stroke_width = (1.5 * u) as f32;
            }
            let (cx, cy) = (w * 0.07, 36.0 * u);
            let compass = p.circle(cx, cy, 44.0 * u, "#FFFFFF");
            compass.opacity = 0.6;
            compass.stroke = Some("#1F3B4D".into());
            compass.stroke_width = (1.5 * u) as f32;
            let needle = 10.0 * u * p.round;
            p.rect(
                cx - needle / 2.0,
                cy - 18.0 * u,
                needle,
                18.0 * u,
                "#C0392B",
            )
            .outline = ShapeKind::TriangleUp;
            p.rect(cx - needle / 2.0, cy, needle, 18.0 * u, "#1F3B4D")
                .outline = ShapeKind::TriangleDown;
            for cell in cells {
                let (left, pad) = (16.0 * u, 6.0 * u);
                let (x, y) = (cell.x - left, cell.y - pad);
                p.rect(x, y, cell.w + left + pad, cell.h + pad * 2.0, "#F3E2BF")
                    .shadow = shadow(0.3, 5.0, 1.0, 2.0, u);
                let middle = cell.y + cell.h / 2.0;
                p.rect(x - 4.0 * u, middle - 0.75 * u, 12.0 * u, 1.5 * u, "#7A5C3A");
                let hole = p.circle(x + 8.0 * u, middle, 9.0 * u, "#9ACFDD");
                hole.stroke = Some("#B89B63".into());
                hole.stroke_width = (1.0 * u) as f32;
            }
        }
        Design::Pitch => {
            p.rect(0.0, 0.0, w, h, CLEAR).pattern =
                stripes("#2A6F2D", 72.0, 36.0, true, false, 1.0, u);
            let line = "#F1F1F1";
            let (ix, iy) = (w * 0.04, h * 0.05);
            p.frame(ix, iy, w - ix * 2.0, h - iy * 2.0, line, 2.0);
            p.rect(w / 2.0 - u, iy, 2.0 * u, h - iy * 2.0, line);
            let centre = p.circle(w / 2.0, h / 2.0, h * 0.32, CLEAR);
            centre.stroke = Some(line.into());
            centre.stroke_width = (2.0 * u) as f32;
            p.circle(w / 2.0, h / 2.0, 6.0 * u, line);
            for (bx, bw) in [(ix, w * 0.1), (w - ix - w * 0.1, w * 0.1)] {
                p.frame(bx, h * 0.3, bw, h * 0.4, line, 2.0);
            }
            for (bx, bw) in [(ix, w * 0.04), (w - ix - w * 0.04, w * 0.04)] {
                p.frame(bx, h * 0.4, bw, h * 0.2, line, 2.0);
            }
            let board = p.rect(w * 0.3, 12.0 * u, w * 0.4, 46.0 * u, "#111111");
            board.stroke = Some("#FFD400".into());
            board.stroke_width = (2.0 * u) as f32;
            for cell in cells {
                p.rect(cell.x, cell.y, cell.w, cell.h, "#121212").shadow =
                    shadow(0.45, 6.0, 0.0, 3.0, u);
            }
        }
        Design::Beach => {
            p.circle(w * 0.88, h * 0.13, 84.0 * u, "#FFC93C").shadow = Some(ShapeShadow {
                color: "#FFE9A0".into(),
                opacity: 0.7,
                blur: (14.0 * u) as f32,
                dx: 0.0,
                dy: 0.0,
            });
            for (x, y, cw, ch) in [
                (0.04, 0.05, 0.12, 0.06),
                (0.1, 0.03, 0.1, 0.07),
                (0.68, 0.16, 0.1, 0.05),
            ] {
                let cloud = p.rect(w * x, h * y, w * cw, h * ch, "#FFFFFF");
                cloud.outline = ShapeKind::Ellipse;
                cloud.opacity = 0.9;
            }
            let sea = p.rect(0.0, h * 0.6, w, h * 0.2, "#2B8DBE");
            sea.pattern = stripes("#56A9D3", 12.0, 0.0, false, true, 0.6, u);
            p.rect(0.0, h * 0.8, w, h * 0.2, "#F1D39A").pattern = dots("#DDB877", 9.0, 1.2, 1.0, u);
            for cell in cells {
                p.rect(cell.x, cell.y, cell.w, cell.h, "#FFFFFF").shadow =
                    shadow(0.25, 8.0, 0.0, 3.0, u);
            }
        }
        Design::Intertitle => {
            p.rect(0.0, 0.0, w, h, CLEAR).pattern = dots("#FFFFFF", 9.0, 0.8, 0.07, u);
            p.rect(w * 0.27, 0.0, u, h, "#FFFFFF").opacity = 0.12;
            p.rect(w * 0.71, h * 0.2, u, h * 0.7, "#FFFFFF").opacity = 0.12;
            let cream = "#E9E1CF";
            // Outside the title band (18 to 54 at 480 lines).
            let (ox, oy) = (w * 0.03, 8.0 * u);
            p.frame(ox, oy, w - ox * 2.0, h - oy * 2.0, cream, 2.0);
            let gap = 8.0 * u;
            p.frame(
                ox + gap,
                oy + gap,
                w - (ox + gap) * 2.0,
                h - (oy + gap) * 2.0,
                cream,
                1.0,
            );
            for (cx, cy) in [(ox, oy), (w - ox, oy), (ox, h - oy), (w - ox, h - oy)] {
                p.circle(cx, cy, 8.0 * u, cream);
            }
            for cell in cells {
                p.rect(cell.x, cell.y + cell.h + 2.0 * u, cell.w, 2.0 * u, CLEAR)
                    .pattern = dots("#6E665A", 6.0, 0.9, 1.0, u);
            }
        }
        Design::Herbarium => {
            p.rect(0.0, 0.0, w, h, CLEAR).pattern = dots("#C4B088", 5.0, 0.6, 0.7, u);
            for (sx, sy, scale) in [
                (w * 0.05, h * 0.16, 1.0),
                (w * 0.94, h * 0.58, 1.1),
                (w * 0.91, h * 0.1, 0.7),
            ] {
                let length = 84.0 * u * scale;
                p.rect(sx, sy, 2.0 * u, length, "#5B6B3A");
                for (step, side) in [(0.1, -1.0), (0.32, 1.0), (0.54, -1.0), (0.76, 1.0)] {
                    let (lw, lh) = (16.0 * u * scale * p.round, 34.0 * u * scale);
                    let x = if side < 0.0 { sx - lw } else { sx + 2.0 * u };
                    let leaf = p.rect(x, sy + length * step - lh / 2.0, lw, lh, "#6B8E3D");
                    leaf.outline = ShapeKind::Ellipse;
                    leaf.fill_to = Some("#8AAE5A".into());
                    leaf.gradient_angle = 90.0;
                }
            }
            for cell in cells {
                p.rect(cell.x, cell.y, cell.w, cell.h, "#FBF8EF").shadow =
                    shadow(0.3, 6.0, 1.0, 3.0, u);
                for tx in [cell.x - 10.0 * u, cell.x + cell.w - 24.0 * u] {
                    p.rect(tx, cell.y - 6.0 * u, 34.0 * u, 12.0 * u, "#EFE6C9")
                        .opacity = 0.85;
                }
            }
        }
        Design::Newspaper => {
            let ink = "#1A1A1A";
            p.rect(w * 0.05, 12.0 * u, w * 0.9, u, ink);
            p.rect(w * 0.05, 60.0 * u, w * 0.9, 3.0 * u, ink);
            p.rect(w * 0.05, 66.0 * u, w * 0.9, u, ink);
            // The closing rule goes under the last title (its height depends
            // on the canvas and on the page buttons).
            let bottom = bounds(cells).map_or(h - 60.0 * u, |(_, _, _, y1)| y1 + 6.0 * u);
            p.rect(w * 0.05, bottom, w * 0.9, u, ink);
            for x in [w * 0.22, w * 0.78] {
                p.rect(x, 76.0 * u, u, bottom - 82.0 * u, ink).opacity = 0.6;
            }
            let lengths = scatter(3, 60);
            for (column, x) in [w * 0.05, w * 0.8].iter().enumerate() {
                let mut y = 80.0 * u;
                let mut index = column * 30;
                while y + 3.0 * u < bottom - 10.0 * u {
                    let share = 0.7 + lengths[index % lengths.len()] * 0.3;
                    p.rect(*x, y, w * 0.15 * share, 3.0 * u, "#9A958C");
                    y += 9.0 * u;
                    index += 1;
                }
            }
            for cell in cells {
                p.rect(cell.x, cell.y + cell.h, cell.w, u, "#C9C3B6");
            }
        }
        Design::Chalkboard => {
            for (x, y, sw, sh) in [(0.08, 0.16, 0.32, 0.22), (0.58, 0.66, 0.36, 0.2)] {
                let smudge = p.rect(w * x, h * y, w * sw, h * sh, "#FFFFFF");
                smudge.outline = ShapeKind::Ellipse;
                smudge.opacity = 0.05;
            }
            let wood = "#8A5A2B";
            let edge = 12.0 * u;
            p.rect(0.0, 0.0, w, edge, wood);
            p.rect(0.0, h - edge, w, edge, wood);
            p.rect(0.0, 0.0, edge, h, wood);
            p.rect(w - edge, 0.0, edge, h, wood);
            p.frame(edge, edge, w - edge * 2.0, h - edge * 2.0, "#5E3A17", 2.0);
            p.rect(w * 0.1, h - edge - 8.0 * u, w * 0.8, 8.0 * u, "#6B4220");
            for (x, color) in [(0.2, "#F4F4EE"), (0.25, "#FFE66D"), (0.74, "#FF9FB2")] {
                p.rect(w * x, h - edge - 14.0 * u, 24.0 * u, 6.0 * u, color)
                    .radius = (2.0 * u) as f32;
            }
            for cell in cells {
                let chalk = p.frame(cell.x, cell.y, cell.w, cell.h, "#EDEDE6", 2.0);
                chalk.dash = (7.0 * u) as f32;
                chalk.radius = (4.0 * u) as f32;
                chalk.opacity = 0.85;
            }
        }
        Design::ArtDeco => {
            let gold = "#C9A44C";
            p.frame(16.0 * u, 16.0 * u, w - 32.0 * u, h - 32.0 * u, gold, 2.0);
            p.frame(24.0 * u, 24.0 * u, w - 48.0 * u, h - 48.0 * u, gold, 1.0);
            for (cx, cy, sx, sy) in [
                (24.0 * u, 24.0 * u, 1.0, 1.0),
                (w - 24.0 * u, 24.0 * u, -1.0, 1.0),
                (24.0 * u, h - 24.0 * u, 1.0, -1.0),
                (w - 24.0 * u, h - 24.0 * u, -1.0, -1.0),
            ] {
                for (size, offset) in [(12.0, 0.0), (7.0, 14.0)] {
                    let side = size * u;
                    let ox = cx + sx * offset * u;
                    let oy = cy + sy * offset * u;
                    let x = if sx > 0.0 { ox } else { ox - side * p.round };
                    let y = if sy > 0.0 { oy } else { oy - side };
                    p.rect(x, y, side * p.round, side, gold);
                }
            }
            let y = 64.0 * u;
            p.rect(w * 0.25, y, w * 0.2, u, gold);
            p.rect(w * 0.55, y, w * 0.2, u, gold);
            let diamond = 14.0 * u * p.round;
            p.rect(w / 2.0 - diamond / 2.0, y - 8.0 * u, diamond, 8.0 * u, gold)
                .outline = ShapeKind::TriangleUp;
            p.rect(w / 2.0 - diamond / 2.0, y, diamond, 8.0 * u, gold)
                .outline = ShapeKind::TriangleDown;
            let base = h - 26.0 * u;
            for (fan_w, fan_h) in [(120.0, 40.0), (90.0, 30.0), (60.0, 20.0)] {
                let fw = fan_w * u * p.round;
                let fan = p.rect(w / 2.0 - fw / 2.0, base - fan_h * u, fw, fan_h * u, CLEAR);
                fan.outline = ShapeKind::TriangleUp;
                fan.stroke = Some(gold.into());
                fan.stroke_width = u as f32;
            }
            for cell in cells {
                let rule_w = cell.w * 0.3;
                p.rect(
                    cell.x + (cell.w - rule_w) / 2.0,
                    cell.y + cell.h,
                    rule_w,
                    u,
                    gold,
                )
                .opacity = 0.6;
            }
        }
        Design::CassetteLabel => {
            let shell = "#232323";
            let edge = 10.0 * u;
            p.rect(0.0, 0.0, w, edge, shell);
            p.rect(0.0, h - edge, w, edge, shell);
            p.rect(0.0, 0.0, edge, h, shell);
            p.rect(w - edge, 0.0, edge, h, shell);
            for (index, color) in ["#D7263D", "#F46036", "#F9C80E", "#2E86AB"]
                .iter()
                .enumerate()
            {
                p.rect(
                    edge,
                    62.0 * u + index as f64 * 6.0 * u,
                    w - edge * 2.0,
                    6.0 * u,
                    color,
                );
            }
            p.rect(w * 0.07, edge, 1.5 * u, h - edge * 2.0, "#E28A8A");
            if let Some((_, y0, _, y1)) = bounds(cells) {
                let columns: Vec<f64> = {
                    let mut xs: Vec<f64> = cells.iter().map(|cell| cell.x + cell.w).collect();
                    xs.sort_by(f64::total_cmp);
                    xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
                    xs
                };
                for right in columns.iter().take(columns.len().saturating_sub(1)) {
                    let next = cells
                        .iter()
                        .map(|c| c.x)
                        .filter(|x| x > right)
                        .fold(f64::MAX, f64::min);
                    p.rect((right + next) / 2.0 - u, y0, 2.0 * u, y1 - y0, CLEAR)
                        .pattern = dots("#AFC3DB", 6.0, 0.9, 1.0, u);
                }
            }
            for cell in cells {
                p.rect(cell.x, cell.y + cell.h, cell.w, u, "#AFC3DB");
            }
        }
        Design::IndexCard => {
            p.frame(4.0 * u, 4.0 * u, w - 8.0 * u, h - 8.0 * u, "#D9C795", 3.0);
            p.rect(w * 0.03, 62.0 * u, w * 0.94, 2.0 * u, "#C0392B");
            for (top, height) in rows(cells) {
                p.rect(w * 0.04, top + height, w * 0.92, u, "#86A9CC");
            }
            p.circle(w / 2.0, h - 26.0 * u, 20.0 * u, "#5E4E35");
        }
        Design::Departures => {
            p.rect(0.0, 0.0, w, 62.0 * u, "#1E1E1E");
            p.rect(0.0, 62.0 * u, w, 2.0 * u, "#FFB000");
            if let Some((x0, _, x1, _)) = bounds(cells) {
                for (index, (top, height)) in rows(cells).into_iter().enumerate() {
                    if index % 2 == 1 {
                        p.rect(x0 - 6.0 * u, top, x1 - x0 + 12.0 * u, height, "#1B1B1B");
                    }
                }
            }
            for cell in cells {
                p.rect(cell.x, cell.y + cell.h / 2.0, cell.w, u, "#050505");
                p.rect(cell.x + cell.w, cell.y, u, cell.h, "#2A2A2A");
            }
        }
    }
    p.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinodisc_domain::TvStandard;

    const ALL: [Design; 18] = [
        Design::Tickets,
        Design::TvGuide,
        Design::BookContents,
        Design::Teletext,
        Design::Swiss,
        Design::Envelope,
        Design::Sprinkles,
        Design::LuggageMap,
        Design::Pitch,
        Design::Beach,
        Design::Intertitle,
        Design::Herbarium,
        Design::Newspaper,
        Design::Chalkboard,
        Design::ArtDeco,
        Design::CassetteLabel,
        Design::IndexCard,
        Design::Departures,
    ];

    #[test]
    fn every_design_draws_template_shapes_with_unique_ids() {
        let canvas = CanvasSpec::new(TvStandard::Ntsc, AspectRatio::SixteenNine);
        let cells = [
            LogicalRect::new(80.0, 100.0, 260.0, 120.0),
            LogicalRect::new(380.0, 100.0, 260.0, 120.0),
            LogicalRect::new(80.0, 250.0, 260.0, 120.0),
        ];
        for design in ALL {
            let shapes = draw(design, canvas, &cells);
            assert!(!shapes.is_empty(), "{design:?}");
            let mut ids: Vec<&str> = shapes.iter().map(|shape| shape.id.as_str()).collect();
            assert!(
                ids.iter().all(|id| id.starts_with("tpl:decor-x")),
                "{design:?}"
            );
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), shapes.len(), "{design:?}");
        }
    }

    #[test]
    fn a_circle_is_round_on_a_wide_dvd() {
        let canvas = CanvasSpec::new(TvStandard::Ntsc, AspectRatio::SixteenNine);
        let shapes = draw(Design::IndexCard, canvas, &[]);
        let hole = shapes
            .iter()
            .find(|shape| shape.outline == ShapeKind::Ellipse)
            .expect("the punched hole");
        // 720×480 shown at 16:9: a stored pixel is 1.185 wide on screen.
        let on_screen = hole.rect.w * (16.0 / 9.0) / 1.5;
        assert!((on_screen - hole.rect.h).abs() <= 1.0, "{:?}", hole.rect);
    }
}
