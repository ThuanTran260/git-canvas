//! The window wallpaper and the liquid glass column panels, rendered once into an image.
//!
//! Real glass (frosted blur, refraction at the rim, directional specular light) is far too
//! slow to draw every frame on the CPU. None of it moves, so it is computed only when the
//! window size, the display scale or a panel's bounds change, and every frame copies it.

use std::cell::RefCell;

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::Renderer as _;
use iced::{Rectangle, Renderer, Size};

use crate::theme::radii;

pub(crate) type Rgb = [f32; 3];

/// Wallpaper colours, from the top of the window to the bottom.
pub(crate) const SKY_TOP: Rgb = rgb(0x0b1c52);
pub(crate) const SKY_BOTTOM: Rgb = rgb(0x04202f);
/// Tint of the glass body, mixed into the frosted wallpaper.
pub(crate) const GLASS_TINT: Rgb = rgb(0x16264a);
pub(crate) const GLASS_TINT_AMOUNT: f32 = 0.42;
/// Vibrancy: how far frosted colours are pushed away from grey.
pub(crate) const SATURATION: f32 = 1.25;
/// Relative luminance the glass body never exceeds, so that `SECONDARY_LABEL` keeps
/// 4.5:1 and small danger text stays readable anywhere on a panel.
pub(crate) const MAX_BODY_LUMINANCE: f32 = 0.038;

/// Width of the refracting rim, in logical pixels. Panel content starts further in.
pub(crate) const LENS_W: f32 = 13.0;
/// How far outwards the rim bends the wallpaper it shows.
pub(crate) const LENS_SHIFT: f32 = 34.0;
/// Blur radii of the rim and of the body.
const LENS_BLUR: f32 = 5.0;
pub(crate) const FROST_BLUR: f32 = 26.0;
/// Panel shadow on the wallpaper.
pub(crate) const SHADOW_BLUR: f32 = 16.0;
pub(crate) const SHADOW_ALPHA: f32 = 0.30;
pub(crate) const SHADOW_DROP: f32 = 4.0;
/// Direction towards the light: above and slightly left.
pub(crate) const LIGHT: [f32; 2] = [-0.50, -0.866];
/// The blurred copies are kept at a fraction of the window resolution.
const SHRINK: usize = 4;

const fn rgb(hex: u32) -> Rgb {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
    ]
}

/// One band of light: bright along its upper edge, fading out below it.
pub(crate) struct Ribbon {
    pub(crate) color: Rgb,
    pub(crate) strength: f32,
    /// Height of the edge at the left side of the window, and its rise to the right.
    pub(crate) start: f32,
    pub(crate) slope: f32,
    pub(crate) wave: f32,
    pub(crate) frequency: f32,
    pub(crate) phase: f32,
    /// Fade length below the edge, as a fraction of the window height.
    pub(crate) fade: f32,
}

pub(crate) const RIBBONS: [Ribbon; 4] = [
    Ribbon {
        color: rgb(0x2f6bff),
        strength: 0.95,
        start: 0.16,
        slope: 0.10,
        wave: 0.11,
        frequency: 4.4,
        phase: 0.4,
        fade: 0.30,
    },
    Ribbon {
        color: rgb(0x7a5cff),
        strength: 0.60,
        start: 0.62,
        slope: -0.52,
        wave: 0.08,
        frequency: 5.2,
        phase: 2.2,
        fade: 0.24,
    },
    Ribbon {
        color: rgb(0x18b8d8),
        strength: 0.85,
        start: 0.86,
        slope: -0.30,
        wave: 0.10,
        frequency: 3.6,
        phase: 1.1,
        fade: 0.26,
    },
    Ribbon {
        color: rgb(0x1fc98b),
        strength: 0.55,
        start: 1.02,
        slope: -0.16,
        wave: 0.07,
        frequency: 5.8,
        phase: 3.4,
        fade: 0.20,
    },
];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Wallpaper colour at a point given as fractions of the window size.
pub(crate) fn wallpaper(u: f32, v: f32) -> Rgb {
    let mut color = mix(SKY_TOP, SKY_BOTTOM, v.clamp(0.0, 1.0));
    for ribbon in &RIBBONS {
        let edge = ribbon.start
            + ribbon.slope * u
            + ribbon.wave * (ribbon.frequency * u + ribbon.phase).sin();
        let below = (v - edge) / ribbon.fade;
        let light = smoothstep(-0.05, 0.05, below) * (-2.2 * below.max(0.0)).exp();
        color = mix(color, ribbon.color, light * ribbon.strength);
    }
    color
}

/// Cheap approximation of relative luminance (gamma 2).
fn luminance(c: Rgb) -> f32 {
    0.2126 * c[0] * c[0] + 0.7152 * c[1] * c[1] + 0.0722 * c[2] * c[2]
}

/// A shrunken copy of the wallpaper, sampled with bilinear filtering.
struct SmallImage {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl SmallImage {
    /// Samples at window pixel coordinates.
    fn sample(&self, x: f32, y: f32) -> Rgb {
        let at = |value: f32, length: usize| {
            let p = ((value + 0.5) / SHRINK as f32 - 0.5).clamp(0.0, (length - 1) as f32);
            let low = p as usize;
            (low, (low + 1).min(length - 1), p - low as f32)
        };
        let (x0, x1, tx) = at(x, self.width);
        let (y0, y1, ty) = at(y, self.height);
        let (top, bottom) = (y0 * self.width, y1 * self.width);
        mix(
            mix(self.pixels[top + x0], self.pixels[top + x1], tx),
            mix(self.pixels[bottom + x0], self.pixels[bottom + x1], tx),
            ty,
        )
    }

    /// Three box blurs, which together are close to a Gaussian.
    fn blurred(&self, radius: f32) -> Self {
        let radius = ((radius / SHRINK as f32).round() as usize).max(1);
        let mut pixels = self.pixels.clone();
        let mut scratch = vec![[0.0; 3]; pixels.len()];
        for _ in 0..3 {
            for y in 0..self.height {
                box_blur(&pixels, &mut scratch, y * self.width, 1, self.width, radius);
            }
            for x in 0..self.width {
                box_blur(&scratch, &mut pixels, x, self.width, self.height, radius);
            }
        }
        Self {
            pixels,
            ..*self
        }
    }
}

/// Blurs one row or column; pixels past either end repeat the last one.
fn box_blur(from: &[Rgb], to: &mut [Rgb], start: usize, step: usize, len: usize, radius: usize) {
    let at = |i: isize| from[start + step * i.clamp(0, len as isize - 1) as usize];
    let radius = radius as isize;
    let scale = 1.0 / (2 * radius + 1) as f32;
    let mut sum = [0.0; 3];
    for i in -radius..=radius {
        let p = at(i);
        sum = [0, 1, 2].map(|c| sum[c] + p[c]);
    }
    for i in 0..len as isize {
        to[start + step * i as usize] = sum.map(|c| c * scale);
        let (add, remove) = (at(i + radius + 1), at(i - radius));
        sum = [0, 1, 2].map(|c| sum[c] + add[c] - remove[c]);
    }
}

/// Signed distance from `(x, y)` to the rounded outline of `rect` (negative inside), and
/// the outward normal of the outline there.
fn rounded_distance(rect: &Rectangle, radius: f32, x: f32, y: f32) -> (f32, [f32; 2]) {
    let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0);
    let dx = x - rect.center_x();
    let dy = y - rect.center_y();
    let qx = dx.abs() - rect.width / 2.0 + radius;
    let qy = dy.abs() - rect.height / 2.0 + radius;
    if qx > 0.0 && qy > 0.0 {
        let length = qx.hypot(qy);
        let normal = [qx / length * dx.signum(), qy / length * dy.signum()];
        (length - radius, normal)
    } else if qx > qy {
        (qx - radius, [dx.signum(), 0.0])
    } else {
        (qy - radius, [0.0, dy.signum()])
    }
}

/// Everything one pixel depends on.
struct Scene<'a> {
    width: f32,
    height: f32,
    scale: f32,
    /// Bounds in physical pixels.
    panels: &'a [Rectangle],
    /// Lightly blurred wallpaper, seen through the rim.
    lens: SmallImage,
    /// Heavily blurred wallpaper, seen through the body.
    frost: SmallImage,
}

impl Scene<'_> {
    fn pixel(&self, x: f32, y: f32) -> Rgb {
        let radius = radii::PANEL * self.scale;
        let mut shade = 0.0_f32;
        let mut covering = None;
        for panel in self.panels {
            let reach = (SHADOW_BLUR + SHADOW_DROP) * self.scale;
            if !panel.expand(reach).contains(iced::Point::new(x, y)) {
                continue;
            }
            let (distance, normal) = rounded_distance(panel, radius, x, y);
            if distance < 0.5 {
                covering = Some((distance, normal, panel));
            }
            let (cast, _) =
                rounded_distance(panel, radius, x, y - SHADOW_DROP * self.scale);
            let falloff = 1.0 - smoothstep(0.0, SHADOW_BLUR * self.scale, cast);
            shade = shade.max(falloff * SHADOW_ALPHA);
        }

        let outside = || {
            let color = wallpaper(x / self.width, y / self.height);
            color.map(|c| c * (1.0 - shade))
        };
        let Some((distance, normal, panel)) = covering else {
            return outside();
        };
        let glass = self.glass(x, y, distance, normal, panel);
        let coverage = (0.5 - distance).clamp(0.0, 1.0);
        if coverage < 1.0 {
            mix(outside(), glass, coverage)
        } else {
            glass
        }
    }

    fn glass(&self, x: f32, y: f32, distance: f32, normal: [f32; 2], panel: &Rectangle) -> Rgb {
        let depth = (-distance / self.scale).max(0.0);

        let body = self.frost.sample(x, y);
        let grey = (body[0] + body[1] + body[2]) / 3.0;
        let body = body.map(|c| (grey + (c - grey) * SATURATION).clamp(0.0, 1.0));
        let body = mix(body, GLASS_TINT, GLASS_TINT_AMOUNT);
        let over = luminance(body) / MAX_BODY_LUMINANCE;
        let body = if over > 1.0 {
            body.map(|c| c / over.sqrt())
        } else {
            body
        };
        if depth >= LENS_W {
            return body;
        }

        // The curved rim bends light the more, the closer it is to the edge.
        let bend = (1.0 - depth / LENS_W).powi(2);
        let shift = LENS_SHIFT * bend * self.scale;
        let seen = self.lens.sample(x + normal[0] * shift, y + normal[1] * shift);
        let mut color = mix(body, seen, 0.85 * bend);

        // Specular light: a thin bright line facing the light, a weaker one opposite,
        // and a soft glow just inside it.
        let facing = normal[0] * LIGHT[0] + normal[1] * LIGHT[1];
        let lit = if facing >= 0.0 {
            0.26 + 0.62 * facing * facing
        } else {
            0.20 + 0.30 * facing * facing
        };
        let line = (1.5 - depth).clamp(0.0, 1.0);
        let glow = (1.0 - depth / 6.0).max(0.0).powi(2) * 0.20;
        // The line runs out along the panel, as a reflection of a light nearby would.
        let along = 1.0 - 0.45 * ((x - panel.x) / panel.width).clamp(0.0, 1.0);
        color = mix(color, [1.0; 3], (lit * (line + glow) * along).clamp(0.0, 1.0));
        color
    }
}

/// Renders the wallpaper with `panels` (logical bounds) as RGBA at `size` physical pixels.
pub fn render(size: Size<u32>, scale: f32, panels: &[Rectangle]) -> Vec<u8> {
    let (width, height) = (size.width as usize, size.height as usize);
    let (w, h) = (width as f32, height as f32);
    let panels: Vec<Rectangle> = panels.iter().map(|panel| *panel * scale).collect();

    let small = SmallImage {
        width: width.div_ceil(SHRINK),
        height: height.div_ceil(SHRINK),
        pixels: (0..height.div_ceil(SHRINK))
            .flat_map(|y| {
                (0..width.div_ceil(SHRINK)).map(move |x| {
                    let at = |i: usize| (i as f32 + 0.5) * SHRINK as f32;
                    wallpaper(at(x) / w, at(y) / h)
                })
            })
            .collect(),
    };
    let scene = Scene {
        width: w,
        height: h,
        scale,
        panels: &panels,
        lens: small.blurred(LENS_BLUR * scale),
        frost: small.blurred(FROST_BLUR * scale),
    };

    let mut pixels = vec![255_u8; width * height * 4];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let rows = height.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (index, band) in pixels.chunks_mut(rows * width * 4).enumerate() {
            let scene = &scene;
            scope.spawn(move || {
                for (row, line) in band.chunks_exact_mut(width * 4).enumerate() {
                    let y = index * rows + row;
                    for (x, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let color = scene.pixel(x as f32 + 0.5, y as f32 + 0.5);
                        // Ordered noise below one step of 8-bit colour hides banding.
                        let noise = ((x * 7 + y * 13) % 16) as f32 / 16.0;
                        for (channel, value) in out.iter_mut().zip(color) {
                            *channel = (value * 255.0 + noise) as u8;
                        }
                    }
                }
            });
        }
    });
    pixels
}

#[derive(PartialEq)]
struct Key {
    size: Size<u32>,
    scale: f32,
    panels: Vec<Rectangle>,
}

/// Holds the last rendered scene.
#[derive(Default)]
pub struct SceneCache(RefCell<Option<(Key, Handle)>>);

impl SceneCache {
    /// Releases the image.
    pub fn clear(&self) {
        *self.0.borrow_mut() = None;
    }

    /// Draws the scene over `bounds`, rendering it first if anything it shows has changed.
    pub fn draw(
        &self,
        renderer: &mut Renderer,
        bounds: Rectangle,
        scale: f32,
        panels: Vec<Rectangle>,
        opacity: f32,
    ) {
        let size = Size::new(
            (bounds.width * scale).round().max(1.0) as u32,
            (bounds.height * scale).round().max(1.0) as u32,
        );
        let key = Key {
            size,
            scale,
            panels,
        };
        let mut cached = self.0.borrow_mut();
        if cached.as_ref().is_none_or(|(last, _)| *last != key) {
            // Release the old image before allocating the new one.
            *cached = None;
            let pixels = render(size, scale, &key.panels);
            *cached = Some((key, Handle::from_rgba(size.width, size.height, pixels)));
        }
        if let Some((_, handle)) = &*cached {
            // Images are drawn above quads of the same layer, so the scene gets its own.
            renderer.with_layer(bounds, |renderer| {
                renderer.draw_image(Image::new(handle.clone()).opacity(opacity), bounds, bounds);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::Color;

    use super::*;
    use crate::glass::{composite_over, contrast_ratio, readable_accent_text, relative_luminance};
    use crate::theme::role;

    const PANELS: [Rectangle; 4] = [
        panel(12.0, 12.0, 232.0, 836.0),
        panel(256.0, 12.0, 760.0, 240.0),
        panel(256.0, 264.0, 760.0, 584.0),
        panel(1028.0, 12.0, 320.0, 836.0),
    ];
    const SIZE: Size<u32> = Size {
        width: 1360,
        height: 860,
    };

    const fn panel(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle {
            x,
            y,
            width,
            height,
        }
    }

    fn at(pixels: &[u8], x: u32, y: u32) -> Color {
        let i = ((y * SIZE.width + x) * 4) as usize;
        Color::from_rgb8(pixels[i], pixels[i + 1], pixels[i + 2])
    }

    #[test]
    fn text_is_readable_everywhere_content_can_sit() {
        let pixels = render(SIZE, 1.0, &PANELS);
        let danger = readable_accent_text(role::DANGER);
        for panel in PANELS {
            let inner = panel.shrink(LENS_W);
            for y in (inner.y as u32..(inner.y + inner.height) as u32).step_by(3) {
                for x in (inner.x as u32..(inner.x + inner.width) as u32).step_by(3) {
                    let body = at(&pixels, x, y);
                    for (text, floor) in [
                        (role::LABEL, 4.5),
                        (role::SECONDARY_LABEL, 4.5),
                        (role::TERTIARY_LABEL, 3.0),
                        (danger, 4.5),
                    ] {
                        let ratio = contrast_ratio(text, body);
                        assert!(ratio >= floor, "({x},{y}) {text:?}: {ratio:.2} < {floor}");
                    }
                    // A hovered ghost danger button washes the panel with red.
                    let hovered = composite_over(role::DANGER.scale_alpha(0.10), body);
                    let ratio = contrast_ratio(danger, hovered);
                    assert!(ratio >= 4.5, "({x},{y}) hovered danger: {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn rim_is_lit_from_above_and_the_body_shows_the_wallpaper_colour() {
        let pixels = render(SIZE, 1.0, &PANELS);
        let light = |x, y| relative_luminance(at(&pixels, x, y));
        // Top rim against the body right below it, and against the bottom rim.
        assert!(light(400, 264) > light(400, 290) + 0.15, "no specular rim");
        assert!(light(400, 264) > light(400, 847), "light must come from above");
        // Frosted, not flat: the body follows the wallpaper behind it.
        let body: Vec<[u8; 4]> = [(130, 300), (600, 560), (1200, 760)]
            .map(|(x, y)| at(&pixels, x, y).into_rgba8())
            .to_vec();
        assert!(body[0] != body[1] && body[1] != body[2], "flat glass: {body:?}");
    }

    #[test]
    fn scene_is_opaque_and_covers_any_size_and_scale() {
        for (size, scale) in [
            (Size::new(1, 1), 1.0),
            (Size::new(331, 203), 1.25),
            (Size::new(640, 400), 2.0),
        ] {
            let pixels = render(size, scale, &[panel(12.0, 12.0, 100.0, 60.0)]);
            assert_eq!(pixels.len(), (size.width * size.height * 4) as usize);
            assert!(pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        }
    }

    #[test]
    fn rounded_distance_is_signed_and_points_outwards() {
        let rect = panel(0.0, 0.0, 100.0, 60.0);
        let (inside, up) = rounded_distance(&rect, 14.0, 50.0, 2.0);
        assert_eq!((inside, up), (-2.0, [0.0, -1.0]));
        let (outside, right) = rounded_distance(&rect, 14.0, 103.0, 30.0);
        assert_eq!((outside, right), (3.0, [1.0, 0.0]));
        // The square corner lies outside the rounded one.
        assert!(rounded_distance(&rect, 14.0, 0.5, 0.5).0 > 4.0);
    }
}
