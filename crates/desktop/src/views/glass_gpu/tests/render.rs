//! Real renders of the glass shader: the pipeline of `GlassPipeline` draws into an offscreen
//! 1360x860 texture and the pixels are read back, so what the tests measure is what the
//! window shows (a non-sRGB target, as with `web-colors`). A machine without any adapter skips
//! them and says so; every Windows machine has at least the software one.
//!
//! Set `gcf_render_dump` to a folder to get the frames as PNG files.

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
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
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

pub struct Offscreen {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: GlassPipeline,
    texture: wgpu::Texture,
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let padded_row = (W * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass readback"),
            size: u64::from(padded_row * H),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Some(Self { device, queue, pipeline, texture, readback, padded_row })
    }

    pub fn render(&self, uniforms: &Uniforms) -> Image {
        let bytes = uniforms.to_bytes(1.0, Size::new(W as f32, H as f32), false);
        self.queue.write_buffer(&self.pipeline.uniform, 0, &bytes);
        let view = self.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glass offscreen pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline.pipeline);
            pass.set_bind_group(0, &self.pipeline.bind_group, &[]);
            pass.draw(0..3, 0..1);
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
