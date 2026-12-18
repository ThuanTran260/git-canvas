//! The moving liquid glass surface on the GPU: the wallpaper, panels, light and waves are one
//! full-window fragment shader (`glass.wgsl`) drawn under the widgets.
//!
//! Everything here that is not wgpu is plain data and time passed in, so it is tested without
//! a window: the uniform layout, the drift clock, the pointer light and the decision when to
//! ask for the next frame. The widget (`shell.rs`) owns a [`SurfaceState`] in its tree and
//! steps it on every `RedrawRequested`, so drift, pointer light and waves cost no message and
//! no view rebuild. On the tiny-skia renderer none of this runs: the shell keeps the static
//! image of `glass_scene.rs`.

use std::time::{Duration, Instant};

use iced::widget::shader::Viewport;
use iced::{Point, Rectangle, Renderer, Size};
use iced_wgpu::primitive::{Pipeline, Primitive, Renderer as _};
use iced_wgpu::wgpu;

use crate::motion::{Spring, Wave, WaveField, MAX_WAVES, WAVE_WIDTH};
use crate::theme::radii;
use crate::views::glass_scene::{
    FROST_BLUR, GLASS_TINT, GLASS_TINT_AMOUNT, LENS_SHIFT, LENS_W, LIGHT, MAX_BODY_LUMINANCE,
    RIBBONS, SATURATION, SHADOW_ALPHA, SHADOW_BLUR, SHADOW_DROP, SKY_BOTTOM, SKY_TOP,
};

/// Panels the shader draws; the shell has at most six.
pub const MAX_PANELS: usize = 8;
/// `Uniforms` in the WGSL: three `vec4`s, then the panels, then the waves.
const FLOATS: usize = 4 * (3 + MAX_PANELS + MAX_WAVES);
pub const UNIFORM_BYTES: usize = FLOATS * 4;
/// Float index of each block; must follow the struct in `glass.wgsl` (tested against it).
const A: usize = 0;
const B: usize = 4;
const POINTER: usize = 8;
const PANELS: usize = 12;
const WAVES: usize = PANELS + 4 * MAX_PANELS;

/// Drift runs at this interval when nothing else moves: the ribbons creep a few px a second,
/// so 30 Hz shows well under a pixel per step. Waves, springs and pointer light ask for every
/// frame instead.
pub const DRIFT_FRAME: Duration = Duration::from_millis(33);
/// A gap longer than this between two drift steps (a hidden or unfocused window) counts as
/// this long, so drift goes on from where it was instead of jumping.
const MAX_DRIFT_STEP: f32 = 0.25;
/// Radius of the pointer light, logical px.
const POINTER_RADIUS: f32 = 150.0;
/// The light's spring is softer than the selection bar's: it trails the pointer a little.
const POINTER_STIFFNESS: f32 = 170.0;
const POINTER_FADE_STIFFNESS: f32 = 90.0;
/// A wave bends the wallpaper by up to this many px; its body and rim light, and the
/// pointer's. The body lifts are small and are capped by the shader's luminance limit.
const WAVE_BEND: f32 = 16.0;
const WAVE_BODY_LIFT: f32 = 0.10;
const WAVE_RIM_LIGHT: f32 = 0.45;
const POINTER_BODY_LIFT: f32 = 0.05;
const POINTER_RIM_LIGHT: f32 = 0.30;

/// What the shader draws at one moment, in logical px.
#[derive(Debug, Clone, Default)]
pub struct SurfaceFrame {
    /// Seconds of drift the wallpaper is at.
    pub drift: f32,
    pub pointer: Point,
    /// `0.0..=1.0`: how much the pointer light shows.
    pub pointer_strength: f32,
    pub waves: Vec<Wave>,
}

/// The shader's uniform block. Built in logical px, scaled when it is uploaded (the scale and
/// size are known only to the renderer).
#[derive(Debug, Clone, Copy)]
pub struct Uniforms {
    floats: [f32; FLOATS],
}

impl Uniforms {
    /// `panels` beyond `MAX_PANELS` are not drawn on the GPU.
    pub fn new(frame: &SurfaceFrame, panels: &[Rectangle]) -> Self {
        let mut floats = [0.0; FLOATS];
        floats[A + 3] = frame.drift;
        floats[B] = panels.len().min(MAX_PANELS) as f32;
        floats[B + 2] = frame.pointer_strength.clamp(0.0, 1.0);
        floats[POINTER] = frame.pointer.x;
        floats[POINTER + 1] = frame.pointer.y;
        for (slot, panel) in panels.iter().take(MAX_PANELS).enumerate() {
            let at = PANELS + 4 * slot;
            floats[at..at + 4].copy_from_slice(&[panel.x, panel.y, panel.width, panel.height]);
        }
        for (slot, wave) in frame.waves.iter().take(MAX_WAVES).enumerate() {
            let at = WAVES + 4 * slot;
            floats[at..at + 4]
                .copy_from_slice(&[wave.origin.x, wave.origin.y, wave.front, wave.amplitude]);
        }
        Self { floats }
    }

    /// The bytes of the block for a target of `physical` px at display `scale`.
    pub fn to_bytes(&self, scale: f32, physical: Size, srgb: bool) -> [u8; UNIFORM_BYTES] {
        let mut floats = self.floats;
        floats[A..A + 3].copy_from_slice(&[physical.width, physical.height, scale]);
        floats[B + 1] = if srgb { 1.0 } else { 0.0 };
        floats[POINTER] *= scale;
        floats[POINTER + 1] *= scale;
        floats[POINTER + 2] = POINTER_RADIUS * scale;
        let count = floats[B] as usize;
        for slot in 0..count {
            let at = PANELS + 4 * slot;
            floats[at..at + 4].iter_mut().for_each(|v| *v *= scale);
        }
        for slot in 0..MAX_WAVES {
            // x, y and the front are lengths; the amplitude is not.
            let at = WAVES + 4 * slot;
            floats[at..at + 3].iter_mut().for_each(|v| *v *= scale);
        }
        let mut bytes = [0_u8; UNIFORM_BYTES];
        for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(floats) {
            *chunk = value.to_le_bytes();
        }
        bytes
    }
}

/// Numbers the shader shares with the CPU image and with the widgets.
fn prelude() -> String {
    let v3 = |c: [f32; 3]| format!("vec3<f32>({:?}, {:?}, {:?})", c[0], c[1], c[2]);
    format!(
        "const SKY_TOP = {};\nconst SKY_BOTTOM = {};\nconst GLASS_TINT = {};\n\
         const GLASS_TINT_AMOUNT = {:?};\nconst SATURATION = {:?};\n\
         const MAX_BODY_LUMINANCE = {:?};\nconst LENS_W = {:?};\nconst LENS_SHIFT = {:?};\n\
         const FROST_BLUR = {:?};\nconst SHADOW_BLUR = {:?};\nconst SHADOW_ALPHA = {:?};\n\
         const SHADOW_DROP = {:?};\nconst LIGHT = vec2<f32>({:?}, {:?});\n\
         const PANEL_RADIUS = {:?};\nconst WAVE_WIDTH = {:?};\nconst WAVE_BEND = {:?};\n\
         const WAVE_BODY_LIFT = {:?};\nconst WAVE_RIM_LIGHT = {:?};\n\
         const POINTER_BODY_LIFT = {:?};\nconst POINTER_RIM_LIGHT = {:?};\n",
        v3(SKY_TOP),
        v3(SKY_BOTTOM),
        v3(GLASS_TINT),
        GLASS_TINT_AMOUNT,
        SATURATION,
        MAX_BODY_LUMINANCE,
        LENS_W,
        LENS_SHIFT,
        FROST_BLUR,
        SHADOW_BLUR,
        SHADOW_ALPHA,
        SHADOW_DROP,
        LIGHT[0],
        LIGHT[1],
        radii::PANEL,
        WAVE_WIDTH,
        WAVE_BEND,
        WAVE_BODY_LIFT,
        WAVE_RIM_LIGHT,
        POINTER_BODY_LIFT,
        POINTER_RIM_LIGHT,
    )
}

/// The ribbons of `glass_scene::RIBBONS` as the calls `wall` makes.
fn ribbon_calls() -> String {
    RIBBONS
        .iter()
        .enumerate()
        .map(|(k, r)| {
            format!(
                "    c = ribbon(c, vec3<f32>({:?}, {:?}, {:?}), {:?}, {:?}, {:?}, {:?}, {:?}, {:?}, {:?}, x, v, soft, t, {:?});\n",
                r.color[0], r.color[1], r.color[2], r.strength, r.start, r.slope, r.wave,
                r.frequency, r.phase, r.fade, k as f32,
            )
        })
        .collect()
}

/// The complete WGSL: the shared numbers, then the shader with the ribbons filled in.
pub fn shader_source() -> String {
    let body = include_str!("glass.wgsl").replace("//@ribbons@", ribbon_calls().trim_end());
    prelude() + &body
}

/// The panels a block of bytes holds, in physical px.
#[cfg(test)]
pub fn panels_in(bytes: &[u8; UNIFORM_BYTES]) -> Vec<Rectangle> {
    let float = |i: usize| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
    (0..float(B) as usize)
        .map(|slot| {
            let at = PANELS + 4 * slot;
            Rectangle::new(Point::new(float(at), float(at + 1)), Size::new(float(at + 2), float(at + 3)))
        })
        .collect()
}

// ---- drift, pointer light and the next frame -------------------------------------------

/// Seconds of drift. It only moves while drift runs, and a long pause counts as a short one,
/// so the wallpaper goes on from where it was.
#[derive(Debug, Clone, Copy, Default)]
pub struct DriftClock {
    phase: f32,
    last: Option<Instant>,
}

impl DriftClock {
    /// The phase at `now`; it moves only when `running`.
    pub fn advance(&mut self, now: Instant, running: bool) -> f32 {
        if running {
            if let Some(before) = self.last {
                let dt = now.saturating_duration_since(before).as_secs_f32();
                self.phase += dt.min(MAX_DRIFT_STEP);
            }
            self.last = Some(now);
        } else {
            // The pause is not counted: the next step after it starts from here.
            self.last = None;
        }
        self.phase
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }
}

/// The light that follows the pointer on springs.
#[derive(Debug, Clone, Copy)]
pub struct PointerLight {
    x: Spring,
    y: Spring,
    strength: Spring,
    last: Option<Instant>,
    placed: bool,
}

impl Default for PointerLight {
    fn default() -> Self {
        Self {
            x: Spring::new(0.0, POINTER_STIFFNESS),
            y: Spring::new(0.0, POINTER_STIFFNESS),
            strength: Spring::new(0.0, POINTER_FADE_STIFFNESS),
            last: None,
            placed: false,
        }
    }
}

impl PointerLight {
    /// Aims at the pointer, or fades out when it left the window (`None`). The first time the
    /// light is put on the pointer, it does not sweep in from a corner.
    pub fn aim(&mut self, at: Option<Point>) {
        match at {
            Some(at) => {
                if !self.placed {
                    self.x = Spring::new(at.x, POINTER_STIFFNESS);
                    self.y = Spring::new(at.y, POINTER_STIFFNESS);
                    self.placed = true;
                }
                self.x.set_target(at.x);
                self.y.set_target(at.y);
                self.strength.set_target(1.0);
            }
            None => self.strength.set_target(0.0),
        }
    }

    /// Puts the light on its target at once (reduced motion).
    pub fn snap(&mut self) {
        self.x.snap();
        self.y.snap();
        self.strength.snap();
        self.last = None;
    }

    pub fn step(&mut self, now: Instant) {
        if self.is_settled() {
            self.last = None;
            return;
        }
        let dt = self
            .last
            .map_or(0.0, |before| now.saturating_duration_since(before).as_secs_f32());
        for spring in [&mut self.x, &mut self.y, &mut self.strength] {
            spring.step(dt);
        }
        self.last = if self.is_settled() { None } else { Some(now) };
    }

    pub fn is_settled(&self) -> bool {
        self.x.is_settled() && self.y.is_settled() && self.strength.is_settled()
    }

    pub fn point(&self) -> Point {
        Point::new(self.x.value, self.y.value)
    }

    pub fn strength(&self) -> f32 {
        self.strength.value.clamp(0.0, 1.0)
    }
}

/// When the surface wants its next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    /// Nothing moves.
    Idle,
    /// Only the slow drift moves: no sooner than this.
    At(Instant),
    /// A wave, the pointer light or a spring moves: the very next frame.
    NextFrame,
}

pub fn redraw_request(now: Instant, drift: bool, waves_alive: bool, light_moving: bool) -> Redraw {
    if waves_alive || light_moving {
        Redraw::NextFrame
    } else if drift {
        Redraw::At(now + DRIFT_FRAME)
    } else {
        Redraw::Idle
    }
}

/// What the app tells the shell about the surface; everything that changes by itself between
/// two messages (drift, waves in flight, the pointer light) the shell works out on its own.
#[derive(Clone, Copy)]
pub struct SurfaceInput<'a> {
    /// The waves as spawned; the shell evaluates them at each frame's own time.
    pub waves: Option<&'a WaveField>,
    /// `App::surface_needs_frames`: visible, no reduced motion, and drift or a wave to show.
    pub awake: bool,
    /// Drift runs: the switch is on, the window is focused and visible, no reduced motion.
    pub drift: bool,
    /// The pointer light shows (no reduced motion).
    pub pointer_light: bool,
}

impl SurfaceInput<'_> {
    /// A surface that never moves.
    pub const STILL: SurfaceInput<'static> = SurfaceInput {
        waves: None,
        awake: false,
        drift: false,
        pointer_light: false,
    };
}

/// What the shell's widget keeps in its tree between frames.
#[derive(Debug, Default)]
pub struct SurfaceState {
    clock: DriftClock,
    light: PointerLight,
    frame: SurfaceFrame,
    /// The pointer as the widget last saw it, to aim the light at.
    cursor: Option<Point>,
}

impl SurfaceState {
    pub fn frame(&self) -> &SurfaceFrame {
        &self.frame
    }

    /// The pointer moved (`None`: it is outside the window). Returns whether the light needs
    /// frames to follow it.
    pub fn on_cursor(&mut self, cursor: Option<Point>, input: &SurfaceInput<'_>) -> bool {
        if cursor == self.cursor {
            return false;
        }
        self.cursor = cursor;
        if !input.pointer_light {
            return false;
        }
        self.light.aim(cursor);
        !self.light.is_settled()
    }

    /// One frame at `now`: steps the clock and the light, evaluates the waves, and says when
    /// the next frame is wanted.
    pub fn tick(&mut self, now: Instant, input: &SurfaceInput<'_>) -> Redraw {
        self.frame.drift = self.clock.advance(now, input.drift);

        if input.pointer_light {
            self.light.aim(self.cursor);
            self.light.step(now);
        } else {
            // Reduced motion: no light at all, and no easing out of it.
            self.light.aim(None);
            self.light.snap();
        }
        self.frame.pointer = self.light.point();
        self.frame.pointer_strength = self.light.strength();

        self.frame.waves.clear();
        if input.awake {
            if let Some(field) = input.waves {
                self.frame.waves.extend(field.waves(now));
            }
        }
        redraw_request(
            now,
            input.drift,
            !self.frame.waves.is_empty(),
            !self.light.is_settled(),
        )
    }
}

// ---- software adapters -----------------------------------------------------------------

/// Whether the machine offers nothing but a software adapter (or none): iced_wgpu 0.14 asks
/// for `force_fallback_adapter: false` and wgpu-core ranks a CPU adapter last, but still
/// picks it when it is the only one, and a full-window shader on it would load the CPU. The
/// app then asks iced for tiny-skia instead.
pub fn only_software(types: impl IntoIterator<Item = wgpu::DeviceType>) -> bool {
    types.into_iter().all(|kind| kind == wgpu::DeviceType::Cpu)
}

/// Looks at the adapters iced_wgpu would choose from (the same backends).
pub fn machine_has_only_software_adapters() -> bool {
    let backends = wgpu::Backends::from_env().unwrap_or_else(wgpu::Backends::all);
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    });
    only_software(
        instance
            .enumerate_adapters(backends)
            .iter()
            .map(|adapter| adapter.get_info().device_type),
    )
}

// ---- wgpu ------------------------------------------------------------------------------

#[derive(Debug)]
struct GlassPrimitive {
    uniforms: Uniforms,
}

struct GlassPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    srgb: bool,
}

impl Pipeline for GlassPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid glass layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("liquid glass uniform"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid glass bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("liquid glass pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liquid glass pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self {
            pipeline,
            uniform,
            bind_group,
            // The shader works in sRGB values; an sRGB target converts them again itself.
            srgb: format.is_srgb(),
        }
    }
}

impl Primitive for GlassPrimitive {
    type Pipeline = GlassPipeline;

    fn prepare(
        &self,
        pipeline: &mut GlassPipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let size = viewport.physical_size();
        let bytes = self.uniforms.to_bytes(
            viewport.scale_factor(),
            Size::new(size.width as f32, size.height as f32),
            pipeline.srgb,
        );
        queue.write_buffer(&pipeline.uniform, 0, &bytes);
    }

    fn draw(&self, pipeline: &GlassPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.bind_group, &[]);
        pass.draw(0..3, 0..1);
        true
    }
}

/// Draws the surface over `bounds`. The caller puts it in a layer of its own, under the
/// widgets, and calls this on the wgpu renderer only.
pub fn draw(renderer: &mut Renderer, bounds: Rectangle, uniforms: Uniforms) {
    renderer.draw_primitive(bounds, GlassPrimitive { uniforms });
}

#[cfg(test)]
mod tests {
    use iced::Color;

    use super::*;
    use crate::glass::{composite_over, contrast_ratio, readable_accent_text};
    use crate::theme::role;

    fn parse() -> naga::Module {
        naga::front::wgsl::parse_str(&shader_source()).unwrap_or_else(|error| {
            panic!("the glass shader does not parse:\n{}", error.emit_to_string(&shader_source()))
        })
    }

    #[test]
    fn the_shader_parses_and_validates() {
        let module = parse();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("the glass shader is valid");
        let entries: Vec<_> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(entries, ["vs", "fs"]);
    }

    /// The Rust block must have the length and field order the WGSL struct declares.
    #[test]
    fn the_uniform_bytes_have_the_length_and_order_the_shader_declares() {
        let module = parse();
        let mut layouter = naga::proc::Layouter::default();
        layouter.update(module.to_ctx()).expect("layout");
        let (handle, ty) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("Uniforms"))
            .expect("struct Uniforms");
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("Uniforms is a struct");
        };
        assert_eq!(layouter[handle].size as usize, UNIFORM_BYTES);
        assert_eq!(*span as usize, UNIFORM_BYTES);
        let offsets: Vec<(String, usize)> = members
            .iter()
            .map(|m| (m.name.clone().unwrap_or_default(), m.offset as usize))
            .collect();
        assert_eq!(
            offsets,
            [
                ("a".to_string(), A * 4),
                ("b".to_string(), B * 4),
                ("pointer".to_string(), POINTER * 4),
                ("panels".to_string(), PANELS * 4),
                ("waves".to_string(), WAVES * 4),
            ]
        );
        // Array lengths: 8 panels and 6 waves of one vec4 each.
        let length = |name: &str| {
            let member = members.iter().find(|m| m.name.as_deref() == Some(name)).expect(name);
            match &module.types[member.ty].inner {
                naga::TypeInner::Array { size: naga::ArraySize::Constant(n), .. } => n.get() as usize,
                other => panic!("{name}: {other:?}"),
            }
        };
        assert_eq!((length("panels"), length("waves")), (MAX_PANELS, MAX_WAVES));
    }

    fn float(bytes: &[u8; UNIFORM_BYTES], index: usize) -> f32 {
        f32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn the_block_carries_the_frame_in_physical_px_in_the_order_of_the_struct() {
        let frame = SurfaceFrame {
            drift: 12.5,
            pointer: Point::new(100.0, 50.0),
            pointer_strength: 0.75,
            waves: vec![Wave { origin: Point::new(10.0, 20.0), front: 30.0, amplitude: 0.5 }],
        };
        let panels = [Rectangle::new(Point::new(12.0, 12.0), Size::new(232.0, 836.0))];
        let bytes = Uniforms::new(&frame, &panels).to_bytes(1.5, Size::new(2040.0, 1290.0), true);
        let at = |i| float(&bytes, i);
        assert_eq!([at(A), at(A + 1), at(A + 2), at(A + 3)], [2040.0, 1290.0, 1.5, 12.5]);
        assert_eq!([at(B), at(B + 1), at(B + 2)], [1.0, 1.0, 0.75]);
        assert_eq!([at(POINTER), at(POINTER + 1)], [150.0, 75.0]);
        assert_eq!(at(POINTER + 2), POINTER_RADIUS * 1.5);
        assert_eq!([at(PANELS), at(PANELS + 1), at(PANELS + 2), at(PANELS + 3)], [18.0, 18.0, 348.0, 1254.0]);
        assert_eq!([at(WAVES), at(WAVES + 1), at(WAVES + 2), at(WAVES + 3)], [15.0, 30.0, 45.0, 0.5]);
        // Unused slots are empty: no wave (amplitude 0) and no panel past the count.
        assert_eq!(at(WAVES + 4 + 3), 0.0);
        let more = vec![panels[0]; 12];
        let capped = Uniforms::new(&frame, &more).to_bytes(1.0, Size::new(1.0, 1.0), false);
        assert_eq!(float(&capped, B), MAX_PANELS as f32);
        assert_eq!(float(&capped, B + 1), 0.0);
    }

    #[test]
    fn the_shader_shares_its_numbers_with_the_cpu_image() {
        let source = shader_source();
        for needle in [
            format!("const MAX_BODY_LUMINANCE = {:?};", MAX_BODY_LUMINANCE),
            format!("const LENS_W = {:?};", LENS_W),
            format!("const PANEL_RADIUS = {:?};", radii::PANEL),
            format!("const WAVE_WIDTH = {:?};", WAVE_WIDTH),
        ] {
            assert!(source.contains(&needle), "missing {needle}");
        }
        assert_eq!(source.matches("c = ribbon(").count(), RIBBONS.len());
        assert!(!source.contains("@ribbons@"), "the marker is replaced");
    }

    // ---- the body colour, copied from the shader --------------------------------------

    type Rgb = [f32; 3];

    fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
    }

    fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
        let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// `wall` of the shader.
    fn wall(x: f32, v: f32, soft: f32, t: f32) -> Rgb {
        let mut c = mix(SKY_TOP, SKY_BOTTOM, v.clamp(0.0, 1.0));
        for (k, r) in RIBBONS.iter().enumerate() {
            let k = k as f32;
            let breathe = 0.012 * ((t * 0.11 + k * 1.7).sin() - (k * 1.7).sin());
            let edge = r.start
                + breathe
                + r.slope * x
                + r.wave * (r.frequency * x + r.phase + t * (0.05 + 0.02 * k)).sin();
            let below = (v - edge) / r.fade;
            let light = smooth(-0.05 * soft, 0.05 * soft, below) * (-2.2 * below.max(0.0)).exp();
            c = mix(c, r.color, light * r.strength);
        }
        c
    }

    fn luminance(c: Rgb) -> f32 {
        0.2126 * c[0] * c[0] + 0.7152 * c[1] * c[1] + 0.0722 * c[2] * c[2]
    }

    /// The glass body of the shader at window fractions `(x, v)`, for a wave `glow`, a pointer
    /// `near` and a sample moved by a wave's bend (`dv`, as a fraction of the height).
    fn body_colour(x: f32, v: f32, t: f32, glow: f32, near: f32, scale_px: f32) -> Rgb {
        let dv = FROST_BLUR * scale_px / 860.0;
        let f = |dy: f32| wall(x, v + dy, 3.0, t);
        let frost: Rgb = [0, 1, 2].map(|i| (f(-dv)[i] + 2.0 * f(0.0)[i] + f(dv)[i]) * 0.25);
        let grey = (frost[0] + frost[1] + frost[2]) / 3.0;
        let mut body = frost.map(|c| (grey + (c - grey) * SATURATION).clamp(0.0, 1.0));
        body = mix(body, GLASS_TINT, GLASS_TINT_AMOUNT);
        for i in 0..3 {
            body[i] += [0.30, 0.45, 0.70][i] * glow * WAVE_BODY_LIFT;
            body[i] += [0.50, 0.60, 0.90][i] * near * POINTER_BODY_LIFT;
        }
        let over = luminance(body) / MAX_BODY_LUMINANCE;
        if over > 1.0 {
            body = body.map(|c| c / over.sqrt());
        }
        body
    }

    #[test]
    fn at_drift_zero_the_wallpaper_is_the_cpu_image() {
        // Same maths as glass_scene's `wallpaper`, so the two renderers agree at rest.
        for (x, v) in [(0.1, 0.1), (0.5, 0.4), (0.9, 0.8), (0.3, 1.0)] {
            let here = wall(x, v, 1.0, 0.0);
            let there = crate::views::glass_scene::wallpaper(x, v);
            for i in 0..3 {
                assert!((here[i] - there[i]).abs() < 1e-5, "({x},{v}) channel {i}");
            }
        }
    }

    #[test]
    fn text_keeps_its_floors_at_every_drift_phase_wave_peak_and_pointer_light() {
        let danger = readable_accent_text(role::DANGER);
        let (w, h) = (1360.0_f32, 860.0_f32);
        let mut worst = f32::INFINITY;
        // Eight drift phases, no wave / one peak / six peaks stacked, with and without the
        // pointer, and a sample bent by a wave.
        for t in [0.0, 7.0, 19.0, 40.0, 83.0, 160.0, 311.0, 1000.0] {
            for (glow, near) in [(0.0, 0.0), (1.0, 0.0), (6.0, 1.0)] {
                for bend in [0.0, 0.01] {
                    for y in (24..836).step_by(36) {
                        for x in (24..1340).step_by(36) {
                            let body = body_colour(x as f32 / w, y as f32 / h + bend, t, glow, near, 1.0);
                            let body = Color::from_rgb(body[0], body[1], body[2]);
                            for (text, floor) in [
                                (role::LABEL, 4.5),
                                (role::SECONDARY_LABEL, 4.5),
                                (role::TERTIARY_LABEL, 3.0),
                                (danger, 4.5),
                            ] {
                                let ratio = contrast_ratio(text, body);
                                worst = worst.min(ratio / floor);
                                assert!(
                                    ratio >= floor,
                                    "t={t} glow={glow} near={near} ({x},{y}) {text:?}: {ratio:.2} < {floor}"
                                );
                            }
                            let hovered = composite_over(role::DANGER.scale_alpha(0.10), body);
                            assert!(contrast_ratio(danger, hovered) >= 4.5, "hovered danger at t={t}");
                        }
                    }
                }
            }
        }
        eprintln!("tightest text contrast against its floor: {worst:.3}x");
    }

    #[test]
    fn the_cap_comes_after_every_light_added_to_the_body() {
        let source = shader_source();
        let cap = source.find("body = body / sqrt(over)").expect("the cap");
        let mut last_addition = 0;
        for (at, _) in source.match_indices("body +=") {
            last_addition = last_addition.max(at);
        }
        assert!(last_addition > 0 && last_addition < cap, "a light is added after the cap");
        assert!(source.contains("MAX_BODY_LUMINANCE"));
    }

    // ---- clock, light, frames ----------------------------------------------------------

    fn t0() -> Instant {
        Instant::now()
    }

    fn after(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn drift_runs_only_while_it_may_and_keeps_its_place() {
        let start = t0();
        let mut clock = DriftClock::default();
        assert_eq!(clock.advance(start, true), 0.0, "the first step has no past");
        let one = clock.advance(after(start, 100), true);
        assert!((one - 0.1).abs() < 1e-4, "{one}");
        // Paused (focus lost, switch off): the phase stays.
        assert_eq!(clock.advance(after(start, 5_000), false), one);
        assert_eq!(clock.advance(after(start, 9_000), false), one);
    }

    #[test]
    fn drift_resumes_without_a_jump_after_a_minute_away() {
        let start = t0();
        let mut clock = DriftClock::default();
        clock.advance(start, true);
        let before = clock.advance(after(start, 1_000), true);
        // Frames stopped for 60 s while unfocused; the next running frame picks up from there.
        let resumed = clock.advance(after(start, 61_000), true);
        assert!(resumed >= before);
        assert!(resumed - before <= MAX_DRIFT_STEP + 1e-4, "jumped {}", resumed - before);
        // Even if it never saw a paused frame in between.
        let mut straight = DriftClock::default();
        straight.advance(start, true);
        let a = straight.advance(after(start, 100), true);
        let b = straight.advance(after(start, 60_100), true);
        assert!(b - a <= MAX_DRIFT_STEP + 1e-4);
    }

    #[test]
    fn the_light_follows_the_pointer_without_sweeping_in_and_then_settles() {
        let start = t0();
        let mut light = PointerLight::default();
        light.aim(Some(Point::new(400.0, 300.0)));
        assert_eq!(light.point(), Point::new(400.0, 300.0), "first placement is in place");
        assert!(!light.is_settled(), "the light is still fading in");
        light.aim(Some(Point::new(700.0, 500.0)));
        let mut previous = light.point().x;
        for ms in (0..1500).step_by(16) {
            light.step(after(start, ms));
            let x = light.point().x;
            assert!(x >= previous - 1e-3 && x <= 700.0 + 1e-3, "no overshoot: {x}");
            previous = x;
        }
        assert!(light.is_settled());
        assert_eq!(light.point(), Point::new(700.0, 500.0));
        assert_eq!(light.strength(), 1.0);
        // Leaving the window fades the light out and then asks for nothing.
        light.aim(None);
        for ms in (1600..3200).step_by(16) {
            light.step(after(start, ms));
        }
        assert!(light.is_settled());
        assert_eq!(light.strength(), 0.0);
    }

    #[test]
    fn frames_follow_what_moves() {
        let now = t0();
        assert_eq!(redraw_request(now, false, false, false), Redraw::Idle);
        assert_eq!(redraw_request(now, true, false, false), Redraw::At(now + DRIFT_FRAME));
        assert_eq!(redraw_request(now, true, true, false), Redraw::NextFrame);
        assert_eq!(redraw_request(now, false, false, true), Redraw::NextFrame);
        assert_eq!(redraw_request(now, false, true, false), Redraw::NextFrame);
    }

    fn input(waves: Option<&WaveField>, drift: bool) -> SurfaceInput<'_> {
        SurfaceInput {
            waves,
            awake: drift || waves.is_some_and(|w| !w.is_empty()),
            drift,
            pointer_light: true,
        }
    }

    const WINDOW: Size = Size::new(1360.0, 860.0);

    #[test]
    fn the_state_asks_for_the_slow_rate_for_drift_and_every_frame_for_waves() {
        let start = t0();
        let mut state = SurfaceState::default();
        let drifting = input(None, true);
        assert_eq!(state.tick(start, &drifting), Redraw::At(start + DRIFT_FRAME));
        assert!(state.frame().waves.is_empty());

        let mut field = WaveField::new();
        assert!(field.spawn(after(start, 100), Point::new(600.0, 400.0), 1.0, WINDOW));
        let frame_at = after(start, 150);
        assert_eq!(state.tick(frame_at, &input(Some(&field), true)), Redraw::NextFrame);
        assert_eq!(state.frame().waves.len(), 1);
        assert!(state.frame().waves[0].front > 0.0);
        // Once the wave is over, drift alone is back at the slow rate, without any pruning.
        let later = after(start, 1_300);
        assert_eq!(state.tick(later, &input(Some(&field), true)), Redraw::At(later + DRIFT_FRAME));
        assert!(state.frame().waves.is_empty());
    }

    #[test]
    fn the_state_goes_idle_when_nothing_moves_and_in_reduced_motion() {
        let start = t0();
        let mut state = SurfaceState::default();
        assert_eq!(state.tick(start, &input(None, false)), Redraw::Idle);
        // Pointer light in flight asks for frames, and stops asking once it has settled.
        assert!(state.on_cursor(Some(Point::new(300.0, 300.0)), &input(None, false)));
        let mut asked = 0;
        for ms in (16..2000).step_by(16) {
            if state.tick(after(start, ms), &input(None, false)) == Redraw::NextFrame {
                asked += 1;
            }
        }
        assert!(asked > 0 && asked < 100, "{asked}");
        assert_eq!(state.tick(after(start, 2_100), &input(None, false)), Redraw::Idle);
        // Reduced motion: no light, no waves, no frames, even with a wave in the field.
        let mut field = WaveField::new();
        field.spawn(after(start, 2_100), Point::new(10.0, 10.0), 1.0, WINDOW);
        let still = SurfaceInput { waves: Some(&field), awake: false, drift: false, pointer_light: false };
        assert_eq!(state.tick(after(start, 2_120), &still), Redraw::Idle);
        assert!(state.frame().waves.is_empty());
        assert_eq!(state.frame().pointer_strength, 0.0);
    }

    #[test]
    fn software_adapters_are_told_apart_from_real_ones() {
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};
        assert!(only_software([]), "no adapter at all: tiny-skia");
        assert!(only_software([Cpu]), "Microsoft Basic Render Driver alone");
        assert!(only_software([Cpu, Cpu]));
        for real in [DiscreteGpu, IntegratedGpu, VirtualGpu, Other] {
            assert!(!only_software([Cpu, real]), "{real:?} beside a software adapter");
        }
    }
}
