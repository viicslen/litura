//! Rounded shapes and icons. CEF has no corner radius or vector icons, so these are drawn as bitmaps.
//!
//! Colors are ARGB with straight alpha, like CEF's own. Positions and sizes are logical pixels.

use cef::*;
use std::{cell::RefCell, collections::HashMap, ops::Range};

/// Bitmaps have twice the logical resolution, which stays sharp on scaled screens.
const SCALE: i32 = 2;
const STROKE_WIDTH: f32 = 1.5;

/// Lines through points in a 16 by 16 box.
pub type Glyph = &'static [&'static [(f32, f32)]];

pub const BACK: Glyph = &[&[(13., 8.), (3., 8.)], &[(7.5, 3.5), (3., 8.), (7.5, 12.5)]];
pub const FORWARD: Glyph = &[&[(3., 8.), (13., 8.)], &[(8.5, 3.5), (13., 8.), (8.5, 12.5)]];
pub const UP: Glyph = &[&[(3.5, 10.), (8., 5.5), (12.5, 10.)]];
pub const DOWN: Glyph = &[&[(3.5, 6.), (8., 10.5), (12.5, 6.)]];
pub const RIGHT: Glyph = &[&[(6., 3.5), (10.5, 8.), (6., 12.5)]];
pub const EDIT: Glyph =
    &[&[(3., 13.), (3.5, 10.), (10.5, 3.), (13., 5.5), (6., 12.5), (3., 13.)], &[(8.8, 4.7), (11.3, 7.2)]];
pub const MORE: Glyph = &[&[(3.5, 8.), (3.6, 8.)], &[(8., 8.), (8.1, 8.)], &[(12.4, 8.), (12.5, 8.)]];
pub const MENU: Glyph = &[
    &[(7.8, 3.3), (8.2, 3.3), (8.2, 3.7), (7.8, 3.7), (7.8, 3.3)],
    &[(7.8, 7.8), (8.2, 7.8), (8.2, 8.2), (7.8, 8.2), (7.8, 7.8)],
    &[(7.8, 12.3), (8.2, 12.3), (8.2, 12.7), (7.8, 12.7), (7.8, 12.3)],
];
/// A magnifying glass with a plus.
pub const ZOOM: Glyph = &[SEARCH[0], SEARCH[1], &[(7., 5.2), (7., 8.8)], &[(5.2, 7.), (8.8, 7.)]];
pub const WINDOW: Glyph = &[&[(2.5, 3.), (13.5, 3.), (13.5, 13.), (2.5, 13.), (2.5, 3.)], &[(2.5, 6.), (13.5, 6.)]];
pub const MINUS: Glyph = &[&[(3., 8.), (13., 8.)]];
pub const FULL_SCREEN: Glyph = &[
    &[(3., 6.), (3., 3.), (6., 3.)],
    &[(10., 3.), (13., 3.), (13., 6.)],
    &[(13., 10.), (13., 13.), (10., 13.)],
    &[(6., 13.), (3., 13.), (3., 10.)],
];
/// A hat above glasses.
pub const PRIVATE: Glyph = &[
    &[(2., 7.), (14., 7.)],
    &[(4., 7.), (5., 2.8), (11., 2.8), (12., 7.)],
    &[(6.8, 11.), (6.2, 12.4), (4.8, 13.), (3.4, 12.4), (2.8, 11.), (3.4, 9.6), (4.8, 9.), (6.2, 9.6), (6.8, 11.)],
    &[
        (13.2, 11.),
        (12.6, 12.4),
        (11.2, 13.),
        (9.8, 12.4),
        (9.2, 11.),
        (9.8, 9.6),
        (11.2, 9.),
        (12.6, 9.6),
        (13.2, 11.),
    ],
    &[(6.8, 11.), (9.2, 11.)],
];
pub const PRINT: Glyph = &[
    &[(4.5, 6.), (4.5, 2.5), (11.5, 2.5), (11.5, 6.)],
    &[(4.5, 11.5), (2.5, 11.5), (2.5, 6.), (13.5, 6.), (13.5, 11.5), (11.5, 11.5)],
    &[(4.5, 9.5), (11.5, 9.5), (11.5, 13.5), (4.5, 13.5), (4.5, 9.5)],
];
pub const CODE: Glyph = &[&[(5.5, 4.), (1.8, 8.), (5.5, 12.)], &[(10.5, 4.), (14.2, 8.), (10.5, 12.)]];
pub const INFO: Glyph = &[HISTORY[0], &[(8., 7.5), (8., 11.)], &[(8., 5.), (8., 5.1)]];
pub const EXIT: Glyph = &[
    &[(9.5, 5.), (9.5, 2.5), (2.5, 2.5), (2.5, 13.5), (9.5, 13.5), (9.5, 11.)],
    &[(6., 8.), (14., 8.)],
    &[(11.5, 5.5), (14., 8.), (11.5, 10.5)],
];
/// A folder with a plus.
pub const GROUP: Glyph = &[
    &[(2., 3.5), (6., 3.5), (7.5, 5.), (14., 5.), (14., 13.), (2., 13.), (2., 3.5)],
    &[(8., 7.), (8., 11.)],
    &[(6., 9.), (10., 9.)],
];
pub const SOUND: Glyph = &[
    &[(2.5, 6.), (5., 6.), (8.5, 3.), (8.5, 13.), (5., 10.), (2.5, 10.), (2.5, 6.)],
    &[(11., 5.5), (12.2, 8.), (11., 10.5)],
];
pub const MUTED: Glyph = &[
    &[(2.5, 6.), (5., 6.), (8.5, 3.), (8.5, 13.), (5., 10.), (2.5, 10.), (2.5, 6.)],
    &[(11., 6.), (14.5, 10.)],
    &[(14.5, 6.), (11., 10.)],
];
/// A page that waits for an answer.
pub const ASKS: Glyph = &[
    &[(2.5, 3.), (13.5, 3.), (13.5, 11.), (8., 11.), (5., 13.8), (5., 11.), (2.5, 11.), (2.5, 3.)],
    &[(8., 5.), (8., 7.2)],
    &[(8., 9.), (8., 9.1)],
];
pub const PLUS: Glyph = &[&[(8., 3.), (8., 13.)], &[(3., 8.), (13., 8.)]];
pub const CLOSE: Glyph = &[&[(4.5, 4.5), (11.5, 11.5)], &[(11.5, 4.5), (4.5, 11.5)]];
pub const OPEN: Glyph = &[&[(4.5, 11.5), (11.5, 4.5)], &[(6., 4.5), (11.5, 4.5), (11.5, 10.)]];
pub const PAGE: Glyph =
    &[&[(9., 2.5), (4., 2.5), (4., 13.5), (12., 13.5), (12., 5.5), (9., 2.5)], &[(9., 2.5), (9., 5.5), (12., 5.5)]];
pub const PIN: Glyph = &[
    &[(5.5, 2.5), (10.5, 2.5)],
    &[(6.5, 2.5), (6.5, 6.5), (4.5, 9.5), (11.5, 9.5), (9.5, 6.5), (9.5, 2.5)],
    &[(8., 9.5), (8., 14.)],
];
pub const SIDE_PANEL: Glyph =
    &[&[(2.5, 3.5), (13.5, 3.5), (13.5, 12.5), (2.5, 12.5), (2.5, 3.5)], &[(10., 3.5), (10., 12.5)]];
pub const TILES: Glyph = &[
    &[(2.5, 3.5), (6.5, 3.5), (6.5, 12.5), (2.5, 12.5), (2.5, 3.5)],
    &[(9.5, 3.5), (13.5, 3.5), (13.5, 12.5), (9.5, 12.5), (9.5, 3.5)],
];
pub const STACKED_TILES: Glyph = &[
    &[(3.5, 2.5), (12.5, 2.5), (12.5, 6.5), (3.5, 6.5), (3.5, 2.5)],
    &[(3.5, 9.5), (12.5, 9.5), (12.5, 13.5), (3.5, 13.5), (3.5, 9.5)],
];
/// Two tiles, crossed out.
pub const UNTILE: Glyph = &[
    &[(2.5, 5.5), (2.5, 12.5), (6.5, 12.5), (6.5, 9.5)],
    &[(5., 3.5), (6.5, 3.5), (6.5, 5.)],
    &[(9.5, 6.5), (9.5, 3.5), (13.5, 3.5), (13.5, 10.5)],
    &[(9.5, 11.), (9.5, 12.5), (11., 12.5)],
    &[(2.5, 2.), (13.5, 14.)],
];
pub const HISTORY: Glyph = &[
    &[
        (8.0, 2.0),
        (11.0, 2.8),
        (13.2, 5.0),
        (14.0, 8.0),
        (13.2, 11.0),
        (11.0, 13.2),
        (8.0, 14.0),
        (5.0, 13.2),
        (2.8, 11.0),
        (2.0, 8.0),
        (2.8, 5.0),
        (5.0, 2.8),
        (8.0, 2.0),
    ],
    &[(8.0, 4.5), (8.0, 8.0), (10.5, 9.5)],
];
const STAR_LINE: &[(f32, f32)] = &[
    (8.0, 1.8),
    (9.8, 5.6),
    (13.9, 6.1),
    (10.9, 9.0),
    (11.6, 13.1),
    (8.0, 11.1),
    (4.4, 13.1),
    (5.1, 9.0),
    (2.1, 6.1),
    (6.2, 5.6),
    (8.0, 1.8),
];
pub const STAR: Glyph = &[STAR_LINE];
/// The lines inside are close enough to fill it.
pub const STAR_FILLED: Glyph = &[
    STAR_LINE,
    &[(8.0, 3.2), (5.3, 11.6), (12.4, 6.7), (3.6, 6.7), (10.7, 11.6), (8.0, 3.2)],
    &[(8.0, 4.5), (8.0, 10.0)],
    &[(6.8, 6.5), (6.4, 9.6), (9.6, 9.6), (9.2, 6.5)],
    &[(5.0, 7.0), (11.0, 7.0)],
];
pub const PUZZLE: Glyph = &[&[
    (2.5, 5.5),
    (6.0, 5.5),
    (5.5, 4.0),
    (6.5, 2.5),
    (8.5, 2.5),
    (9.5, 4.0),
    (9.0, 5.5),
    (12.0, 5.5),
    (12.0, 8.0),
    (13.5, 8.0),
    (14.2, 9.2),
    (13.5, 10.5),
    (12.0, 10.5),
    (12.0, 13.5),
    (2.5, 13.5),
    (2.5, 5.5),
]];
pub const TRASH: Glyph = &[
    &[(2.5, 4.5), (13.5, 4.5)],
    &[(6.0, 4.5), (6.0, 2.5), (10.0, 2.5), (10.0, 4.5)],
    &[(4.0, 4.5), (4.6, 13.5), (11.4, 13.5), (12.0, 4.5)],
];
pub const KEY: Glyph = &[
    &[(8.5, 8.0), (7.6, 10.1), (5.5, 11.0), (3.4, 10.1), (2.5, 8.0), (3.4, 5.9), (5.5, 5.0), (7.6, 5.9), (8.5, 8.0)],
    &[(8.5, 8.0), (14.0, 8.0), (14.0, 10.5)],
    &[(11.5, 8.0), (11.5, 10.0)],
];
pub const LOCK: Glyph = &[
    &[(3.5, 7.0), (12.5, 7.0), (12.5, 13.5), (3.5, 13.5), (3.5, 7.0)],
    &[(5.5, 7.0), (5.5, 4.5), (6.5, 2.8), (8.0, 2.3), (9.5, 2.8), (10.5, 4.5), (10.5, 7.0)],
];
pub const WARNING: Glyph =
    &[&[(8., 2.5), (14., 13.), (2., 13.), (8., 2.5)], &[(8., 6.5), (8., 9.)], &[(8., 11.), (8., 11.1)]];
/// Two sliders.
pub const SLIDERS: Glyph = &[
    &[(7., 5.), (6.4, 6.4), (5., 7.), (3.6, 6.4), (3., 5.), (3.6, 3.6), (5., 3.), (6.4, 3.6), (7., 5.), (13.5, 5.)],
    &[
        (9., 11.),
        (9.6, 9.6),
        (11., 9.),
        (12.4, 9.6),
        (13., 11.),
        (12.4, 12.4),
        (11., 13.),
        (9.6, 12.4),
        (9., 11.),
        (2.5, 11.),
    ],
];
pub const GEAR: Glyph = &[
    &[
        (6.5, 3.6),
        (6.5, 1.6),
        (9.5, 1.6),
        (9.5, 3.6),
        (11.1, 4.5),
        (12.8, 3.5),
        (14.3, 6.1),
        (12.6, 7.1),
        (12.6, 8.9),
        (14.3, 9.9),
        (12.8, 12.5),
        (11.1, 11.5),
        (9.5, 12.4),
        (9.5, 14.4),
        (6.5, 14.4),
        (6.5, 12.4),
        (4.9, 11.5),
        (3.2, 12.5),
        (1.7, 9.9),
        (3.4, 8.9),
        (3.4, 7.1),
        (1.7, 6.1),
        (3.2, 3.5),
        (4.9, 4.5),
        (6.5, 3.6),
    ],
    &[(8., 6.1), (9.3, 6.7), (9.9, 8.), (9.3, 9.3), (8., 9.9), (6.7, 9.3), (6.1, 8.), (6.7, 6.7), (8., 6.1)],
];
pub const DOWNLOAD: Glyph =
    &[&[(8., 2.5), (8., 10.)], &[(4.5, 6.5), (8., 10.), (11.5, 6.5)], &[(3., 13.5), (13., 13.5)]];
pub const SEARCH: Glyph = &[
    &[
        (11., 7.),
        (10.5, 9.),
        (9., 10.5),
        (7., 11.),
        (5., 10.5),
        (3.5, 9.),
        (3., 7.),
        (3.5, 5.),
        (5., 3.5),
        (7., 3.),
        (9., 3.5),
        (10.5, 5.),
        (11., 7.),
    ],
    &[(10., 10.), (13.5, 13.5)],
];
pub const RELOAD: Glyph = &[
    &[
        (13., 6.),
        (11.5, 4.5),
        (9.3, 3.2),
        (6.7, 3.2),
        (4.5, 4.5),
        (3.2, 6.7),
        (3.2, 9.3),
        (4.5, 11.5),
        (6.7, 12.8),
        (9.3, 12.8),
        (11.5, 11.5),
        (12.8, 9.3),
    ],
    &[(13., 2.5), (13., 6.), (9.5, 6.)],
];

/// A rounded rectangle inside a view of the given size, which stays empty for `pad` around it.
#[derive(Clone, Copy, PartialEq)]
pub struct Rounded {
    pub width: i32,
    pub height: i32,
    pub pad: (i32, i32),
    /// Of the left and the right corners.
    pub radii: (i32, i32),
    pub fill: u32,
    pub outline: u32,
}

impl Rounded {
    pub fn image(&self) -> Option<Image> {
        image(self.width, self.height, self.alike(), |x, y| self.color_at(x, y))
    }

    /// The columns and rows between the corners.
    fn alike(&self) -> [Range<i32>; 2] {
        let corner = self.radii.0.max(self.radii.1) + 1;
        [(self.pad.0, self.width), (self.pad.1, self.height)].map(|(pad, size)| pad + corner..size - pad - corner)
    }

    fn color_at(&self, x: f32, y: f32) -> u32 {
        let half = |size: i32, pad: i32| (size as f32 / 2.0 - pad as f32).max(0.0);
        let (half_width, half_height) = (half(self.width, self.pad.0), half(self.height, self.pad.1));
        let radius = if x < self.width as f32 / 2.0 { self.radii.0 } else { self.radii.1 };
        let radius = (radius as f32).min(half_width).min(half_height);
        let dx = (x - self.width as f32 / 2.0).abs() - half_width + radius;
        let dy = (y - self.height as f32 / 2.0).abs() - half_height + radius;
        let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
        fade(mix(self.fill, self.outline, coverage(-1.0 - distance)), coverage(distance))
    }
}

/// Covers what lies outside a rounded corner, and outlines it. `right` and `bottom` say which corner it is.
pub fn corner(radius: i32, right: bool, bottom: bool, color: u32, outline: u32) -> Option<Image> {
    let size = radius as f32;
    image(radius, radius, [0..0, 0..0], |x, y| {
        let dx = if right { x } else { size - x };
        let dy = if bottom { y } else { size - y };
        let inside = size - dx.hypot(dy);
        fade(mix(outline, color, coverage(inside)), coverage(inside - 1.0))
    })
}

type GlyphKey = (*const [&'static [(f32, f32)]], u32);

thread_local! {
    /// Every icon that was drawn, by its lines and color. There are few colors, so this stays small.
    static GLYPHS: RefCell<HashMap<GlyphKey, Image>> = RefCell::default();
}

pub fn glyph(lines: Glyph, color: u32) -> Option<Image> {
    let key: GlyphKey = (lines, color);
    if let Some(known) = GLYPHS.with_borrow(|known| known.get(&key).cloned()) {
        return Some(known);
    }
    let new = image(16, 16, [0..0, 0..0], |x, y| {
        let segments = lines.iter().flat_map(|line| line.windows(2));
        let nearest = segments.map(|ends| distance_to_segment((x, y), ends[0], ends[1])).fold(f32::MAX, f32::min);
        fade(color, coverage(nearest - STROKE_WIDTH / 2.0))
    })?;
    GLYPHS.with_borrow_mut(|known| known.insert(key, new.clone()));
    Some(new)
}

fn distance_to_segment(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let along = ((point.0 - from.0) * dx + (point.1 - from.1) * dy) / (dx * dx + dy * dy);
    let along = along.clamp(0.0, 1.0);
    (point.0 - from.0 - along * dx).hypot(point.1 - from.1 - along * dy)
}

/// How much of a pixel lies inside an edge that is `distance` away. Negative distances are inside.
fn coverage(distance: f32) -> f32 {
    (0.5 - distance * SCALE as f32).clamp(0.0, 1.0)
}

fn alpha(color: u32) -> f32 {
    (color >> 24) as f32 / 255.0
}

pub fn fade(color: u32, opacity: f32) -> u32 {
    let alpha = (alpha(color) * opacity * 255.0).round() as u32;
    alpha << 24 | color & 0x00FF_FFFF
}

/// Goes from one color to another. Each counts by its alpha, so fading from transparent adds no tint.
pub fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let (from_weight, to_weight) = (alpha(from) * (1.0 - amount), alpha(to) * amount);
    let total = from_weight + to_weight;
    if total <= 0.0 {
        return 0;
    }
    [16, 8, 0].iter().fold(((total * 255.0).round() as u32) << 24, |color, shift| {
        let channel = |color: u32| (color >> shift & 0xFF) as f32;
        let mixed = (channel(from) * from_weight + channel(to) * to_weight) / total;
        color | (mixed.round() as u32) << shift
    })
}

fn image(width: i32, height: i32, alike: [Range<i32>; 2], color_at: impl Fn(f32, f32) -> u32) -> Option<Image> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let pixels = pixels(width, height, alike, color_at);
    let image = image_create()?;
    let (width, height) = (width * SCALE, height * SCALE);
    let added =
        image.add_bitmap(SCALE as f32, width, height, ColorType::RGBA_8888, AlphaType::PREMULTIPLIED, Some(&pixels));
    (added != 0).then_some(image)
}

/// All columns in the first range of `alike` look the same, and all rows in the second. So they get drawn only once.
fn pixels(width: i32, height: i32, alike: [Range<i32>; 2], color_at: impl Fn(f32, f32) -> u32) -> Vec<u8> {
    let [columns, rows] = alike;
    let repeats = |alike: &Range<i32>, pixel: i32| alike.contains(&(pixel / SCALE)) && pixel / SCALE > alike.start;
    let (width, height) = (width * SCALE, height * SCALE);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let row_length = (width * 4) as usize;
    for y in 0..height {
        if repeats(&rows, y) {
            pixels.extend_from_within(pixels.len() - row_length..);
            continue;
        }
        for x in 0..width {
            if repeats(&columns, x) {
                pixels.extend_from_within(pixels.len() - 4..);
                continue;
            }
            let logical = |pixel: i32| (pixel as f32 + 0.5) / SCALE as f32;
            let color = color_at(logical(x), logical(y));
            let premultiplied = |shift: u32| ((color >> shift & 0xFF) * (color >> 24) / 255) as u8;
            pixels.extend([premultiplied(16), premultiplied(8), premultiplied(0), (color >> 24) as u8]);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_corners_and_keeps_padding_empty() {
        let shape =
            Rounded { width: 40, height: 40, pad: (4, 0), radii: (10, 2), fill: 0xFF11_2233, outline: 0xFF44_5566 };
        assert_eq!(shape.color_at(20.0, 20.0), 0xFF11_2233);
        assert_eq!(shape.color_at(20.0, 0.25), 0xFF44_5566);
        assert_eq!(shape.color_at(4.5, 0.5) >> 24, 0);
        assert_eq!(shape.color_at(34.5, 1.5), 0xFF11_2233);
        assert_eq!(shape.color_at(5.5, 1.5) >> 24, 0);
        assert_eq!(shape.color_at(2.0, 20.0) >> 24, 0);
    }

    #[test]
    fn repeating_pixels_changes_nothing() {
        let shape =
            Rounded { width: 50, height: 40, pad: (6, 2), radii: (10, 2), fill: 0x8011_2233, outline: 0xFF44_5566 };
        for shape in [shape, Rounded { width: 20, height: 12, ..shape }] {
            let drawn = |alike| pixels(shape.width, shape.height, alike, |x, y| shape.color_at(x, y));
            assert!(drawn(shape.alike()) == drawn([0..0, 0..0]));
        }
    }

    #[test]
    fn mixes_colors() {
        assert_eq!(mix(0xFF00_0000, 0xFFFF_FFFF, 0.0), 0xFF00_0000);
        assert_eq!(mix(0xFF00_0000, 0xFFFF_FFFF, 1.0), 0xFFFF_FFFF);
        assert_eq!(mix(0x00FF_FFFF, 0xFF20_4060, 0.5), 0x8020_4060);
    }
}
