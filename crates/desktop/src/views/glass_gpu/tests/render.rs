//! Real renders of the glass shader: the pipeline of `GlassPipeline` draws into an offscreen
//! 1360x860 texture and the pixels are read back, so what the tests measure is what the
//! window shows (a non-sRGB target, as with `web-colors`). A machine without any adapter skips
//! them and says so; every Windows machine has at least the software one.
//!
//! Set `gcf_render_dump` to a folder to get the frames as PNG files.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use super::*;
use crate::motion::{WaveField, WAVE_SECS};

const W: u32 = 1360;
const H: u32 = 860;
const WINDOW: Size = Size { width: W as f32, height: H as f32 };
/// A heatmap cell in the upper left part of the centre panel.
const ORIGIN: Point = Point { x: 330.0, y: 125.0 };
/// The shell's four panels at 1360x860: sidebar, the two centre panels, inspector.
const PANELS_1360: [(f32, f32, f32, f32); 4] = [
    (12.0, 12.0, 232.0, 836.0),
    (256.0, 12.0, 760.0, 244.0),
    (256.0, 268.0, 760.0, 580.0),
    (1028.0, 12.0, 320.0, 836.0),
];

pub struct Image {
    px: Vec<u8>,
}

impl Image {
    pub(crate) fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * W + x) * 4) as usize;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }

    fn save(&self, name: &str) {
        let Some(dir) = std::env::var_os("gcf_render_dump") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("dump folder");
        image::RgbaImage::from_raw(W, H, self.px.clone())
            .expect("image")
            .save(dir.join(name))
            .expect("png");
    }
}

/// What a frame is made of, bottom to top.
enum Step {
    Glass(Box<GlassPrimitive>),
    /// White content at x, y, width, height.
    White(u32, u32, u32, u32),
}

fn glass(pass: Pass, uniforms: Uniforms) -> Step {
    Step::Glass(Box::new(GlassPrimitive { uniforms, pass }))
}

pub struct Offscreen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: RefCell<GlassPipeline>,
    texture: wgpu::Texture,
    /// Rows of 0xff, to copy white content from.
    white: wgpu::Buffer,
    readback: wgpu::Buffer,
    padded_row: u32,
}

impl Offscreen {
    /// `None` when the machine has no adapter at all.
    pub fn new() -> Option<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread().build().ok()?;
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = [false, true].into_iter().find_map(|fallback| {
            runtime
                .block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    force_fallback_adapter: fallback,
                    compatible_surface: None,
                }))
                .ok()
        })?;
        let (device, queue) =
            runtime.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let pipeline = GlassPipeline::new(&device, &queue, format);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glass offscreen"),
            size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let padded_row = (W * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass readback"),
            size: u64::from(padded_row * H),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let white = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("white content"),
            size: u64::from(padded_row * H),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        queue.write_buffer(&white, 0, &vec![0xff; (padded_row * H) as usize]);
        let pipeline = RefCell::new(pipeline);
        Some(Self { device, queue, pipeline, texture, white, readback, padded_row })
    }

    pub fn render(&self, uniforms: &Uniforms) -> Image {
        self.draw(&[glass(Pass::Surface, *uniforms)])
    }

    /// One frame the way iced draws it: every pass is prepared before the first is drawn, and
    /// all of them go to the GPU together.
    fn draw(&self, steps: &[Step]) -> Image {
        let viewport = Viewport::with_physical_size(Size::new(W, H), 1.0);
        let whole = Rectangle::with_size(WINDOW);
        for step in steps {
            if let Step::Glass(primitive) = step {
                let pipeline = &mut self.pipeline.borrow_mut();
                primitive.prepare(pipeline, &self.device, &self.queue, &whole, &viewport);
            }
        }
        let view = self.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (at, step) in steps.iter().enumerate() {
            match step {
                Step::Glass(primitive) => {
                    let load = if at == 0 { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load };
                    let mut target = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("glass offscreen pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    assert!(primitive.draw(&self.pipeline.borrow(), &mut target));
                }
                &Step::White(x, y, width, height) => encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: &self.white,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(self.padded_row),
                            rows_per_image: Some(H),
                        },
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x, y, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                ),
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(H),
                },
            },
            wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.expect("map the readback"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let mapped = slice.get_mapped_range();
        let mut px = Vec::with_capacity((W * H * 4) as usize);
        for row in mapped.chunks(self.padded_row as usize).take(H as usize) {
            px.extend_from_slice(&row[..(W * 4) as usize]);
        }
        drop(mapped);
        self.readback.unmap();
        Image { px }
    }
}

fn panels() -> Vec<Rectangle> {
    PANELS_1360
        .iter()
        .map(|&(x, y, w, h)| Rectangle::new(Point::new(x, y), Size::new(w, h)))
        .collect()
}

/// The waves one wave of `strength` has `ms` after it was spawned at `ORIGIN`.
fn waves_at(strength: f32, ms: u64) -> Vec<Wave> {
    let t0 = Instant::now();
    let mut field = WaveField::new();
    assert!(field.spawn(t0, ORIGIN, strength, WINDOW), "the wave is accepted");
    field.waves(t0 + Duration::from_millis(ms)).collect()
}

fn frame_of(waves: Vec<Wave>) -> Uniforms {
    Uniforms::new(&SurfaceFrame { waves, ..Default::default() }, &panels())
}

fn largest_channel_diff(a: &Image, b: &Image, x: u32, y: u32) -> u8 {
    let (p, q) = (a.at(x, y), b.at(x, y));
    (0..3).map(|i| p[i].abs_diff(q[i])).max().unwrap()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Zone {
    /// Within `WAVE_WIDTH` of the front.
    Band,
    /// Behind the band, up to three and a half widths from the front.
    Wake,
    Outside,
}

fn zone(x: u32, y: u32, wave: &Wave) -> Zone {
    let (dx, dy) = (x as f32 + 0.5 - wave.origin.x, y as f32 + 0.5 - wave.origin.y);
    let off = (dx * dx + dy * dy).sqrt() - wave.front;
    if off.abs() < WAVE_WIDTH {
        Zone::Band
    } else if off < 0.0 && off > -3.5 * WAVE_WIDTH {
        Zone::Wake
    } else {
        Zone::Outside
    }
}

/// How far `px` is inside a panel (negative in a gap), the distance to its nearest edge.
fn depth(x: u32, y: u32) -> f32 {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    PANELS_1360
        .iter()
        .map(|&(x, y, w, h)| (px - x).min(x + w - px).min(py - y).min(y + h - py))
        .fold(f32::NEG_INFINITY, f32::max)
}

#[derive(Debug)]
struct Stats {
    median: f32,
    share_8: f32,
    max: u8,
    count: usize,
}

fn stats(mut diffs: Vec<u8>) -> Stats {
    assert!(!diffs.is_empty(), "no pixel in the zone");
    diffs.sort_unstable();
    let n = diffs.len();
    Stats {
        median: f32::from(diffs[n / 2]),
        share_8: diffs.iter().filter(|&&d| d >= 8).count() as f32 / n as f32,
        max: diffs[n - 1],
        count: n,
    }
}

/// The differences between the resting frame and the frame with `waves`, by zone.
struct Measured {
    band: Stats,
    /// The band over panel bodies only (4 px inside the lens), where text is.
    band_bodies: Stats,
    band_gaps: Stats,
    outside: Stats,
}

fn measure(gpu: &Offscreen, rest: &Image, waves: Vec<Wave>, name: &str) -> Measured {
    let wave = waves[0];
    let shown = gpu.render(&frame_of(waves));
    shown.save(name);
    let (mut band, mut bodies, mut gaps, mut outside) = (vec![], vec![], vec![], vec![]);
    for y in 0..H {
        for x in 0..W {
            let d = largest_channel_diff(rest, &shown, x, y);
            match zone(x, y, &wave) {
                Zone::Band => {
                    band.push(d);
                    let inside = depth(x, y);
                    if inside > LENS_W + 4.0 {
                        bodies.push(d);
                    } else if inside < 0.0 {
                        gaps.push(d);
                    }
                }
                Zone::Wake => {}
                Zone::Outside => outside.push(d),
            }
        }
    }
    Measured {
        band: stats(band),
        band_bodies: stats(bodies),
        band_gaps: stats(gaps),
        outside: stats(outside),
    }
}

fn rest_frame(gpu: &Offscreen) -> Image {
    let rest = gpu.render(&frame_of(vec![]));
    rest.save("rest.png");
    rest
}

macro_rules! gpu_or_skip {
    () => {
        match Offscreen::new() {
            Some(gpu) => gpu,
            None => {
                eprintln!("SKIPPED: no wgpu adapter on this machine");
                return;
            }
        }
    };
}

#[test]
fn a_full_wave_shows_across_bodies_gaps_and_rims() {
    let gpu = gpu_or_skip!();
    let rest = rest_frame(&gpu);
    for ms in [250, 400, 600] {
        let m = measure(&gpu, &rest, waves_at(1.0, ms), &format!("wave-1.0-{ms}ms.png"));
        eprintln!("strength 1.0 at {ms} ms: band {:?}\n   bodies {:?}\n   gaps {:?}\n   outside {:?}", m.band, m.band_bodies, m.band_gaps, m.outside);
        assert!(m.band.median >= 14.0, "{ms} ms: band median {}", m.band.median);
        assert!(m.band.share_8 >= 0.6, "{ms} ms: {:.2} of the band at 8 or more", m.band.share_8);
        assert!(m.band_bodies.median >= 14.0, "{ms} ms: bodies median {}", m.band_bodies.median);
    }
}

#[test]
fn weaker_waves_scale_down_a_medium_one_is_visible_and_a_small_one_a_hint() {
    let gpu = gpu_or_skip!();
    let rest = rest_frame(&gpu);
    for ms in [250, 400, 600] {
        let medium = measure(&gpu, &rest, waves_at(0.35, ms), &format!("wave-0.35-{ms}ms.png"));
        let small = measure(&gpu, &rest, waves_at(0.15, ms), &format!("wave-0.15-{ms}ms.png"));
        eprintln!("{ms} ms: strength 0.35 band median {} (share 8+: {:.2}); 0.15 band median {} (max {})",
            medium.band.median, medium.band.share_8, small.band.median, small.band.max);
        assert!(medium.band.median >= 6.0, "{ms} ms: 0.35 band median {}", medium.band.median);
        assert!((2.0..=8.0).contains(&small.band.median), "{ms} ms: 0.15 band median {}", small.band.median);
    }
}

#[test]
fn nothing_changes_ahead_of_the_wave_or_far_behind_it_and_the_resting_frame_returns() {
    let gpu = gpu_or_skip!();
    let rest = rest_frame(&gpu);
    for (strength, ms) in [(1.0, 250), (1.0, 400), (1.0, 600), (0.35, 400), (0.15, 400)] {
        let m = measure(&gpu, &rest, waves_at(strength, ms), "outside.png");
        eprintln!("strength {strength} at {ms} ms: outside max {} over {} px", m.outside.max, m.outside.count);
        assert!(m.outside.max < 2, "strength {strength} at {ms} ms: outside changes by {}", m.outside.max);
    }
    // Over: the field has no wave left, and the frame is the resting one bit for bit.
    let t0 = Instant::now();
    let mut field = WaveField::new();
    field.spawn(t0, ORIGIN, 1.0, WINDOW);
    let after = t0 + Duration::from_secs_f32(WAVE_SECS + 0.05);
    let over: Vec<Wave> = field.waves(after).collect();
    assert!(over.is_empty());
    assert_eq!(gpu.render(&frame_of(over)).px, rest.px);
}

#[test]
fn the_shader_agrees_with_the_cpu_copy_on_panel_bodies_with_a_wave_crossing() {
    let gpu = gpu_or_skip!();
    let mut waves = waves_at(1.0, 350);
    // A second wave from the other side, so the two cross inside the centre panel.
    let t0 = Instant::now();
    let mut field = WaveField::new();
    assert!(field.spawn(t0, Point::new(1000.0, 700.0), 1.0, WINDOW));
    waves.extend(field.waves(t0 + Duration::from_millis(300)));
    let shown = gpu.render(&frame_of(waves.clone()));
    shown.save("two-waves.png");
    let mut worst = 0.0_f32;
    let mut checked = 0;
    for y in (40..H).step_by(23) {
        for x in (30..W).step_by(29) {
            if depth(x, y) < LENS_W + 6.0 {
                continue;
            }
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let terms = wave_terms(p, &waves);
            let body = body_colour((p[0] + terms.bend[0]) / W as f32, (p[1] + terms.bend[1]) / H as f32, 0.0, terms, 0.0, 1.0);
            let got = shown.at(x, y);
            for i in 0..3 {
                let off = (got[i] as f32 - body[i] * 255.0).abs();
                worst = worst.max(off);
                assert!(off <= 3.0, "({x},{y}) channel {i}: shader {} cpu {:.1}", got[i], body[i] * 255.0);
            }
            checked += 1;
        }
    }
    eprintln!("{checked} body pixels checked, largest shader/cpu difference {worst:.2} of 255");
    assert!(checked > 200);
}

#[test]
fn the_shader_agrees_with_the_cpu_copy_under_drift_and_the_pointer_light() {
    let gpu = gpu_or_skip!();
    let pointer = Point::new(600.0, 420.0);
    let drift = 37.0;
    let frame = SurfaceFrame { drift, pointer, pointer_strength: 1.0, waves: vec![] };
    let shown = gpu.render(&Uniforms::new(&frame, &panels()));
    let mut worst = 0.0_f32;
    let mut lit = 0;
    for y in (40..H).step_by(19) {
        for x in (30..W).step_by(23) {
            if depth(x, y) < LENS_W + 6.0 {
                continue;
            }
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let to = [(px - pointer.x) / POINTER_RADIUS, (py - pointer.y) / POINTER_RADIUS];
            let near = (-(to[0] * to[0] + to[1] * to[1])).exp();
            if near > 0.3 {
                lit += 1;
            }
            let body = body_colour(px / W as f32, py / H as f32, drift, WaveTerms::default(), near, 1.0);
            let got = shown.at(x, y);
            for i in 0..3 {
                let off = (got[i] as f32 - body[i] * 255.0).abs();
                worst = worst.max(off);
                assert!(off <= 3.0, "({x},{y}) channel {i}: shader {} cpu {:.1}", got[i], body[i] * 255.0);
            }
        }
    }
    eprintln!("{lit} pixels under the light, largest shader/cpu difference {worst:.2} of 255");
    assert!(lit > 20);
}

/// With no wave and no pointer light, at drift 0, the shader draws the static glass of
/// `glass_scene.rs`, which is what the tiny-skia renderer shows, rims included: at least 99.9 %
/// of the pixels are within 3 of 255 and none is more than 8 apart. No pixel is left out. (The
/// static image blurs for real and the shader takes a handful of taps.)
#[test]
fn at_rest_the_shader_draws_the_static_glass_rims_included() {
    let gpu = gpu_or_skip!();
    let shown = rest_frame(&gpu);
    let still = Image { px: crate::views::glass_scene::render(iced::Size::new(W, H), 1.0, &panels()) };
    still.save("static.png");
    let (mut bodies, mut rims, mut gaps) = (vec![], vec![], vec![]);
    for y in 0..H {
        for x in 0..W {
            let inside = depth(x, y);
            let d = largest_channel_diff(&shown, &still, x, y);
            if inside < 0.0 {
                gaps.push(d);
            } else if inside < LENS_W + 4.0 {
                rims.push(d);
            } else {
                bodies.push(d);
            }
        }
    }
    let over = |zone: &[u8]| zone.iter().filter(|&&d| d > 3).count();
    let counts = [over(&bodies), over(&rims), over(&gaps)];
    let share = counts.iter().sum::<usize>() as f32 / (W * H) as f32;
    let (bodies, rims, gaps) = (stats(bodies), stats(rims), stats(gaps));
    eprintln!("static glass vs shader, 0 of {} pixels left out", W * H);
    eprintln!("   bodies {bodies:?}\n   rims {rims:?}\n   gaps {gaps:?}");
    eprintln!("   pixels more than 3 apart (bodies, rims, gaps): {counts:?}");
    assert!(share <= 0.001, "{:.3} % of the pixels are more than 3 of 255 apart", share * 100.0);
    for (name, zone) in [("bodies", &bodies), ("rims", &rims), ("gaps", &gaps)] {
        assert!(zone.max <= 8, "{name}: largest difference {} of 255", zone.max);
    }
}

// ---- veils and panel opacity -----------------------------------------------------------

/// Everything the glass can do at once: drift, the pointer's light and a wave.
fn busy_frame() -> SurfaceFrame {
    SurfaceFrame {
        drift: 37.0,
        pointer: Point::new(420.0, 300.0),
        pointer_strength: 1.0,
        waves: waves_at(1.0, 350),
    }
}

fn busy() -> Uniforms {
    Uniforms::new(&busy_frame(), &panels())
}

/// White content across a gap, rims and bodies.
const CONTENT: (u32, u32, u32, u32) = (200, 180, 400, 200);

fn white() -> Step {
    Step::White(CONTENT.0, CONTENT.1, CONTENT.2, CONTENT.3)
}

fn veil(x: u32, y: u32, w: u32, h: u32, alpha: f32) -> Veil {
    let bounds = Rectangle::new(Point::new(x as f32, y as f32), Size::new(w as f32, h as f32));
    Veil { bounds, alpha }
}

fn over_content(alpha: f32) -> Veil {
    veil(CONTENT.0, CONTENT.1, CONTENT.2, CONTENT.3, alpha)
}

fn under(uniforms: Uniforms) -> Step {
    glass(Pass::Surface, uniforms)
}

fn veiled(uniforms: Uniforms, veils: &[Veil]) -> Step {
    glass(Pass::Veils, uniforms.with_veils(veils))
}

fn within(x: u32, y: u32, (left, top, w, h): (u32, u32, u32, u32)) -> bool {
    (left..left + w).contains(&x) && (top..top + h).contains(&y)
}

/// Every pixel of `shown` is within 1 of 255 of what `expected` says for it.
fn assert_each_pixel(shown: &Image, expected: impl Fn(u32, u32) -> [f32; 3]) {
    for y in 0..H {
        for x in 0..W {
            let (got, want) = (shown.at(x, y), expected(x, y));
            for i in 0..3 {
                let off = (f32::from(got[i]) - want[i]).abs();
                assert!(off <= 1.0, "({x},{y}): {got:?} instead of {want:?}");
            }
        }
    }
}

fn channels(image: &Image, x: u32, y: u32) -> [f32; 3] {
    let p = image.at(x, y);
    [p[0], p[1], p[2]].map(f32::from)
}

/// Whether `panel` covers the pixel, the squares of its round corners left out.
fn in_glass(x: u32, y: u32, panel: Rectangle) -> bool {
    let (dx, dy) = (x as f32 + 0.5 - panel.x, y as f32 + 0.5 - panel.y);
    let inside = |off: f32| {
        (off..panel.width - off).contains(&dx)
            && (radii::PANEL - off..panel.height - radii::PANEL + off).contains(&dy)
    };
    inside(0.0) || inside(radii::PANEL)
}

/// `top` over `base` at `alpha`.
fn blend(base: [f32; 3], top: [f32; 3], alpha: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| base[i] + (top[i] - base[i]) * alpha)
}

#[test]
fn a_full_veil_gives_back_the_bare_glass() {
    let gpu = gpu_or_skip!();
    let bare = gpu.render(&busy());
    let covered = gpu.draw(&[under(busy()), white()]);
    assert_eq!(covered.at(300, 250), [255; 4], "the content is there");
    let shown = gpu.draw(&[under(busy()), white(), veiled(busy(), &[over_content(1.0)])]);
    shown.save("veil-full.png");
    assert_each_pixel(&shown, |x, y| channels(&bare, x, y));
}

#[test]
fn half_a_veil_lets_half_through() {
    let gpu = gpu_or_skip!();
    let bare = gpu.render(&busy());
    for alpha in [0.25, 0.5] {
        let shown = gpu.draw(&[under(busy()), white(), veiled(busy(), &[over_content(alpha)])]);
        shown.save(&format!("veil-{alpha}.png"));
        assert_each_pixel(&shown, |x, y| {
            let glass = channels(&bare, x, y);
            if within(x, y, CONTENT) { blend([255.0; 3], glass, alpha) } else { glass }
        });
    }
}

#[test]
fn outside_the_veil_nothing_changes() {
    let gpu = gpu_or_skip!();
    let covered = gpu.draw(&[under(busy()), white()]);
    let bare = gpu.render(&busy());
    // Two veils inside the content, the full number of them being the last one drawn.
    let mut veils = vec![veil(0, 0, 0, 0, 1.0); MAX_VEILS];
    let (first, last) = ((210, 190, 90, 50), (450, 300, 33, 21));
    veils[0] = veil(210, 190, 90, 50, 1.0);
    veils[MAX_VEILS - 1] = veil(450, 300, 33, 21, 1.0);
    let shown = gpu.draw(&[under(busy()), white(), veiled(busy(), &veils)]);
    for y in 0..H {
        for x in 0..W {
            let hidden = within(x, y, first) || within(x, y, last);
            let from = if hidden { &bare } else { &covered };
            assert_eq!(shown.at(x, y), from.at(x, y), "({x},{y})");
        }
    }
}

/// Content that fades inside content that fades.
#[test]
fn veils_over_each_other_multiply() {
    let gpu = gpu_or_skip!();
    let bare = gpu.render(&busy());
    let inner = (300, 200, 100, 100);
    let veils = [veil(300, 200, 100, 100, 0.5), over_content(0.5)];
    let shown = gpu.draw(&[under(busy()), white(), veiled(busy(), &veils)]);
    assert_each_pixel(&shown, |x, y| {
        let glass = channels(&bare, x, y);
        match (within(x, y, inner), within(x, y, CONTENT)) {
            (true, _) => blend([255.0; 3], glass, 0.75),
            (false, true) => blend([255.0; 3], glass, 0.5),
            _ => glass,
        }
    });
}

/// The three passes of one frame, each with its own uniforms.
#[test]
fn the_boot_cover_lies_over_the_veils() {
    let gpu = gpu_or_skip!();
    let bare = gpu.render(&busy());
    let bare_wall = Uniforms::new(&busy_frame(), &[]);
    let wall = gpu.render(&bare_wall);
    let shown = gpu.draw(&[
        under(busy()),
        white(),
        veiled(busy(), &[over_content(1.0)]),
        glass(Pass::Cover, bare_wall.faded(0.5)),
    ]);
    assert_each_pixel(&shown, |x, y| blend(channels(&bare, x, y), channels(&wall, x, y), 0.5));
}

#[test]
fn a_panel_at_opacity_zero_is_wallpaper() {
    let gpu = gpu_or_skip!();
    let mut fewer = panels();
    fewer.remove(2);
    let without = gpu.render(&Uniforms::new(&busy_frame(), &fewer));
    let gone = gpu.render(&busy().with_panel_opacity(&[1.0, 1.0, 0.0, 1.0]));
    gone.save("panel-gone.png");
    assert!(gone.px == without.px, "glass, rim and shadow are gone");
    let whole = gpu.render(&busy());
    assert!(gpu.render(&busy().with_panel_opacity(&[1.0; 4])).px == whole.px);
    // Half way the glass, its rim included, is half way too: the panel's own shadow does not
    // show through it. Round it, where the deepest of several shadows counts, it is between the
    // two, give or take 3 of 255. (No wave here: its light is cut off at white.)
    let calm = SurfaceFrame { waves: vec![], ..busy_frame() };
    let without = gpu.render(&Uniforms::new(&calm, &fewer));
    let whole = Uniforms::new(&calm, &panels());
    let half = gpu.render(&whole.with_panel_opacity(&[1.0, 1.0, 0.5]));
    let whole = gpu.render(&whole);
    half.save("panel-half.png");
    let panel = panels()[2];
    for py in 0..H {
        for px in 0..W {
            let (a, b) = (channels(&without, px, py), channels(&whole, px, py));
            let (got, want) = (channels(&half, px, py), blend(a, b, 0.5));
            let glass = in_glass(px, py, panel);
            for i in 0..3 {
                if glass {
                    assert!((got[i] - want[i]).abs() <= 1.5, "({px},{py}): {got:?} {want:?}");
                }
                let (low, high) = (a[i].min(b[i]) - 3.0, a[i].max(b[i]) + 3.0);
                assert!((low..=high).contains(&got[i]), "({px},{py}): {got:?} of {a:?} {b:?}");
            }
        }
    }
}

/// Pixels of the glass as it was before panels could fade and content could be veiled: x, y,
/// the colour at rest and the colour of `busy`. Gaps, then rims, corners and bodies.
type Spot = (u32, u32, [u8; 3], [u8; 3]);
const SPOTS: [Spot; 26] = [
    (4, 4, [11, 28, 82], [11, 28, 82]),
    (700, 5, [10, 25, 75], [10, 25, 75]),
    (1355, 430, [17, 106, 137], [14, 39, 87]),
    (600, 855, [10, 67, 65], [9, 62, 69]),
    (249, 60, [9, 23, 63], [9, 23, 63]),
    (250, 400, [14, 38, 88], [36, 43, 108]),
    (250, 700, [8, 27, 51], [11, 73, 96]),
    (1021, 300, [29, 45, 112], [23, 59, 152]),
    (640, 261, [58, 64, 166], [11, 32, 77]),
    (13, 300, [30, 62, 132], [32, 66, 142]),
    // The edge of a ribbon seen bent by the rim.
    (15, 195, [29, 68, 165], [19, 48, 116]),
    (15, 203, [28, 67, 161], [24, 58, 141]),
    (243, 500, [80, 88, 152], [73, 84, 135]),
    (600, 12, [175, 181, 199], [176, 181, 199]),
    (900, 255, [107, 121, 186], [108, 117, 179]),
    (500, 269, [31, 54, 108], [75, 98, 151]),
    (1016, 620, [8, 49, 69], [8, 53, 74]),
    (1347, 700, [51, 77, 98], [53, 101, 123]),
    (1100, 847, [121, 162, 157], [119, 150, 154]),
    (15, 15, [9, 22, 64], [9, 22, 64]),
    (1343, 843, [7, 46, 47], [9, 60, 57]),
    (262, 16, [197, 200, 209], [197, 200, 209]),
    (128, 430, [12, 40, 93], [30, 43, 116]),
    (640, 140, [11, 32, 81], [15, 45, 118]),
    (640, 560, [12, 37, 81], [15, 39, 84]),
    (1190, 430, [9, 51, 89], [13, 38, 91]),
];

/// The glass itself did not change with them. 3 of 255 leave room for another GPU's rounding.
/// A wanted change of the look changes these numbers too.
#[test]
fn the_glass_looks_as_it_did_before_it_could_fade() {
    let gpu = gpu_or_skip!();
    let (rest, busy) = (rest_frame(&gpu), gpu.render(&busy()));
    for (x, y, at_rest, when_busy) in SPOTS {
        for (name, shown, want) in [("rest", &rest, at_rest), ("busy", &busy, when_busy)] {
            let got = shown.at(x, y);
            let off = (0..3).map(|i| got[i].abs_diff(want[i])).max().unwrap();
            assert!(off <= 3, "{name} ({x},{y}): {got:?} instead of {want:?}");
        }
    }
}

/// A panel that grows over another one that fades (Explore) has no hole where they meet.
#[test]
fn a_fading_panel_leaves_the_one_under_it_whole() {
    let gpu = gpu_or_skip!();
    let big = Rectangle::new(Point::new(256.0, 12.0), Size::new(1092.0, 836.0));
    let small = Rectangle::new(Point::new(600.0, 300.0), Size::new(300.0, 200.0));
    let alone = gpu.render(&Uniforms::new(&busy_frame(), &[big]));
    let both = Uniforms::new(&busy_frame(), &[big, small]);
    assert!(gpu.render(&both.with_panel_opacity(&[1.0, 0.0])).px == alone.px, "gone");
    let fading = gpu.render(&both.with_panel_opacity(&[1.0, 0.3]));
    fading.save("panel-over-panel.png");
    for (x, y) in [(750, 400), (650, 350), (850, 450)] {
        assert_eq!(fading.at(x, y), alone.at(x, y), "the same body at {x},{y}");
    }
    // The panel that grows comes last: nothing of the fading ones shows on it, rims included.
    let last = Uniforms::new(&busy_frame(), &[small, big]).with_panel_opacity(&[0.3, 1.0]);
    let grown = gpu.render(&last);
    for y in 0..H {
        for x in 0..W {
            if in_glass(x, y, big) {
                assert_eq!(grown.at(x, y), alone.at(x, y), "({x},{y})");
            }
        }
    }
}

/// The luminance-weighted value of an 8-bit pixel.
fn weighted(p: [u8; 4]) -> f32 {
    0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])
}

/// Water has no dark outline: inside panel bodies the troughs never take a pixel under 55 % of
/// its resting value, and ahead of the crest the luminance changes by at most 3 of 255 from one
/// pixel to the next.
#[test]
fn in_the_bodies_the_troughs_stay_soft() {
    let gpu = gpu_or_skip!();
    let rest = rest_frame(&gpu);
    let body = |x: u32, y: u32| depth(x, y) > LENS_W;
    let mut crossing = waves_at(1.0, 350);
    let t0 = Instant::now();
    let mut field = WaveField::new();
    assert!(field.spawn(t0, Point::new(1000.0, 700.0), 1.0, WINDOW));
    crossing.extend(field.waves(t0 + Duration::from_millis(300)));
    let mut cases: Vec<(String, Vec<Wave>)> = [150, 250, 300, 400, 450, 600, 800]
        .into_iter()
        .map(|ms| (format!("one wave at {ms} ms"), waves_at(1.0, ms)))
        .collect();
    cases.push(("two waves crossing".into(), crossing));
    let (mut darkest, mut steepest) = (f32::INFINITY, 0.0_f32);
    for (name, waves) in cases {
        let shown = gpu.render(&frame_of(waves.clone()));
        let (mut ratio, mut step) = (f32::INFINITY, 0.0_f32);
        for y in 0..H - 1 {
            for x in 0..W - 1 {
                if !body(x, y) {
                    continue;
                }
                let here = weighted(shown.at(x, y));
                ratio = ratio.min(here / weighted(rest.at(x, y)));
                let ahead = waves.iter().any(|w| {
                    let off = (x as f32 + 0.5 - w.origin.x).hypot(y as f32 + 0.5 - w.origin.y) - w.front;
                    off > 0.0 && off < 1.3 * WAVE_WIDTH
                });
                if ahead {
                    for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                        if body(nx, ny) {
                            step = step.max((weighted(shown.at(nx, ny)) - here).abs());
                        }
                    }
                }
            }
        }
        eprintln!("{name}: darkest body pixel {ratio:.2} of rest, largest step ahead of the crest {step:.2}");
        darkest = darkest.min(ratio);
        steepest = steepest.max(step);
    }
    assert!(darkest >= 0.55, "a body pixel falls to {darkest:.2} of its resting value");
    assert!(steepest <= 3.0, "luminance steps by {steepest:.2} between two pixels ahead of the crest");
}
