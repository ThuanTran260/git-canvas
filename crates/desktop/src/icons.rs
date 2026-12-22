use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use git_canvas_core::workflow::StepId;
use iced::widget::canvas;
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::theme::role;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepIconKind {
    Sync,
    Repo,
    Paint,
    Commits,
    Push,
}

impl StepIconKind {
    #[allow(dead_code)]
    pub fn from_step(step: StepId) -> Self {
        match step {
            StepId::Sync => Self::Sync,
            StepId::Repo => Self::Repo,
            StepId::Paint => Self::Paint,
            StepId::Commits => Self::Commits,
            StepId::Push => Self::Push,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Sync,
    Repo,
    Paint,
    Commits,
    Push,
    Check,
    Alert,
    GitHub,
    Folder,
    ReducedMotion,
    Help,
    Close,
    Refresh,
    Schedule,
    Undo,
    WarningTriangle,
    MagicWand,
    CloudUpload,
    ChevronDown,
    ChevronUp,
    /// A small tree of joined nodes, for the Explore map.
    Explore,
}

impl IconKind {
    pub fn from_step(step: StepId) -> Self {
        match step {
            StepId::Sync => Self::Sync,
            StepId::Repo => Self::Repo,
            StepId::Paint => Self::Paint,
            StepId::Commits => Self::Commits,
            StepId::Push => Self::Push,
        }
    }
}

pub fn icon<'a, Message: 'a>(kind: IconKind, size: f32, color: Color) -> Element<'a, Message> {
    canvas(IconProgram { kind, color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

pub fn brand_icon<'a, Message: 'a>(size: f32) -> Element<'a, Message> {
    canvas(BrandIconProgram)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct IconProgram {
    kind: IconKind,
    color: Color,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IconCacheKey {
    kind: IconKind,
    color: [u8; 4],
    width_bits: u32,
    height_bits: u32,
}

#[derive(Default)]
struct IconCacheState {
    cache: canvas::Cache,
    last_key: Cell<Option<IconCacheKey>>,
}

impl<Message> canvas::Program<Message> for IconProgram {
    type State = IconCacheState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let key = IconCacheKey {
            kind: self.kind,
            color: self.color.into_rgba8(),
            width_bits: bounds.width.to_bits(),
            height_bits: bounds.height.to_bits(),
        };
        if state.last_key.get() != Some(key) {
            state.cache.clear();
            state.last_key.set(Some(key));
        }

        vec![state.cache.draw(renderer, bounds.size(), |frame| {
            let side = bounds.width.min(bounds.height);
            if side <= 0.0 {
                return;
            }
            let scale = side / 24.0;
            let ox = (bounds.width - side) * 0.5;
            let oy = (bounds.height - side) * 0.5;

            if self.kind == IconKind::GitHub {
                let path = build_svg_path(
                    "M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0 1 12 6.844a9.59 9.59 0 0 1 2.504.337c1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.019 10.019 0 0 0 22 12.017C22 6.484 17.522 2 12 2Z",
                    ox,
                    oy,
                    scale,
                );
                frame.fill(&path, self.color);
                return;
            }

            let base_stroke = if self.kind == IconKind::Check {
                2.2
            } else {
                2.0
            };
            let stroke = canvas::Stroke::default()
                .with_color(self.color)
                .with_width(base_stroke * scale)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round);

            let pt = |x: f32, y: f32| Point::new(ox + x * scale, oy + y * scale);
            let stroke_d = |frame: &mut canvas::Frame, d: &str| {
                let p = build_svg_path(d, ox, oy, scale);
                frame.stroke(&p, stroke);
            };
            let stroke_line = |frame: &mut canvas::Frame, x1: f32, y1: f32, x2: f32, y2: f32| {
                let p = canvas::Path::line(pt(x1, y1), pt(x2, y2));
                frame.stroke(&p, stroke);
            };
            let stroke_circle = |frame: &mut canvas::Frame, cx: f32, cy: f32, r: f32| {
                let p = canvas::Path::circle(pt(cx, cy), r * scale);
                frame.stroke(&p, stroke);
            };

            match self.kind {
                IconKind::Sync => {
                    stroke_d(frame, "M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8");
                    stroke_d(frame, "M3 3v5h5");
                    stroke_d(frame, "M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16");
                    stroke_d(frame, "M16 16h5v5");
                }
                IconKind::Repo => {
                    stroke_line(frame, 6.0, 3.0, 6.0, 15.0);
                    stroke_circle(frame, 18.0, 6.0, 3.0);
                    stroke_circle(frame, 6.0, 18.0, 3.0);
                    stroke_d(frame, "M18 9a9 9 0 0 1-9 9");
                }
                IconKind::Paint => {
                    stroke_d(frame, "m14.622 17.897-10.68-2.913");
                    stroke_d(
                        frame,
                        "M18.376 2.622a1 1 0 1 1 3.002 3.002L17.36 9.643a.5.5 0 0 0 0 .707l.944.944a2.41 2.41 0 0 1 0 3.408l-.944.944a.5.5 0 0 1-.707 0L8.354 7.348a.5.5 0 0 1 0-.707l.944-.944a2.41 2.41 0 0 1 3.408 0l.944.944a.5.5 0 0 0 .707 0z",
                    );
                    stroke_d(
                        frame,
                        "M9 8c-1.804 2.71-3.97 3.46-6.583 3.948a.507.507 0 0 0-.302.819l7.32 8.883a1 1 0 0 0 1.185.204C12.735 20.405 16 16.792 16 15",
                    );
                }
                IconKind::Commits => {
                    stroke_circle(frame, 12.0, 12.0, 3.0);
                    stroke_line(frame, 3.0, 12.0, 9.0, 12.0);
                    stroke_line(frame, 15.0, 12.0, 21.0, 12.0);
                }
                IconKind::Push => {
                    stroke_d(frame, "M12 17V3");
                    stroke_d(frame, "m6 9 6-6 6 6");
                    stroke_d(frame, "M4 21h16");
                }
                IconKind::Check => {
                    stroke_d(frame, "M20 6 9 17l-5-5");
                }
                IconKind::Alert => {
                    stroke_circle(frame, 12.0, 12.0, 10.0);
                    stroke_line(frame, 12.0, 8.0, 12.0, 12.0);
                    stroke_line(frame, 12.0, 16.0, 12.01, 16.0);
                }
                IconKind::GitHub => unreachable!(),
                IconKind::Folder => {
                    stroke_d(
                        frame,
                        "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z",
                    );
                }
                IconKind::ReducedMotion => {
                    stroke_circle(frame, 12.0, 12.0, 9.0);
                    stroke_line(frame, 10.0, 9.0, 10.0, 15.0);
                    stroke_line(frame, 14.0, 9.0, 14.0, 15.0);
                }
                IconKind::Help => {
                    stroke_circle(frame, 12.0, 12.0, 10.0);
                    stroke_d(frame, "M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3");
                    stroke_line(frame, 12.0, 17.0, 12.01, 17.0);
                }
                IconKind::Close => {
                    stroke_d(frame, "M18 6 6 18");
                    stroke_d(frame, "m6 6 12 12");
                }
                IconKind::Refresh => {
                    stroke_d(frame, "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8");
                    stroke_d(frame, "M3 3v5h5");
                }
                IconKind::Schedule => {
                    stroke_circle(frame, 12.0, 12.0, 10.0);
                    stroke_d(frame, "M12 6v6l4 2");
                }
                IconKind::Undo => {
                    stroke_d(frame, "M3 7v6h6");
                    stroke_d(frame, "M21 17a9 9 0 0 0-9-9 9 9 0 0 0-6 2.3L3 13");
                }
                IconKind::WarningTriangle => {
                    stroke_d(
                        frame,
                        "m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z",
                    );
                    stroke_d(frame, "M12 9v4");
                    stroke_d(frame, "M12 17h.01");
                }
                IconKind::MagicWand => {
                    stroke_d(
                        frame,
                        "m21.64 3.64-1.28-1.28a1.21 1.21 0 0 0-1.72 0L2.36 18.64a1.21 1.21 0 0 0 0 1.72l1.28 1.28a1.21 1.21 0 0 0 1.72 0L21.64 5.36a1.21 1.21 0 0 0 0-1.72",
                    );
                    stroke_d(frame, "m14 7 3 3");
                    stroke_d(frame, "M5 6v4");
                    stroke_d(frame, "M19 14v4");
                    stroke_d(frame, "M10 2v2");
                    stroke_d(frame, "M7 8H3");
                    stroke_d(frame, "M21 16h-4");
                    stroke_d(frame, "M11 3H9");
                }
                IconKind::CloudUpload => {
                    stroke_d(frame, "M12 13v8");
                    stroke_d(
                        frame,
                        "M4 14.899A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.5 8.242",
                    );
                    stroke_d(frame, "m8 17 4-4 4 4");
                }
                IconKind::ChevronDown => {
                    stroke_d(frame, "m6 9 6 6 6-6");
                }
                IconKind::ChevronUp => {
                    stroke_d(frame, "m18 15-6-6-6 6");
                }
                IconKind::Explore => {
                    stroke_circle(frame, 5.0, 12.0, 3.0);
                    stroke_circle(frame, 19.0, 5.0, 3.0);
                    stroke_circle(frame, 19.0, 19.0, 3.0);
                    stroke_line(frame, 8.0, 11.0, 16.0, 6.0);
                    stroke_line(frame, 8.0, 13.0, 16.0, 18.0);
                }
            }
        })]
    }
}

#[derive(Default)]
struct BrandIconCacheState {
    cache: canvas::Cache,
    last_size: Cell<Option<(u32, u32)>>,
}

struct BrandIconProgram;

impl<Message> canvas::Program<Message> for BrandIconProgram {
    type State = BrandIconCacheState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let key = (bounds.width.to_bits(), bounds.height.to_bits());
        if state.last_size.get() != Some(key) {
            state.cache.clear();
            state.last_size.set(Some(key));
        }

        vec![state.cache.draw(renderer, bounds.size(), |frame| {
            let side = bounds.width.min(bounds.height);
            if side <= 0.0 {
                return;
            }
            let scale = side / 64.0;
            let ox = (bounds.width - side) * 0.5;
            let oy = (bounds.height - side) * 0.5;

            let outer = canvas::Path::rounded_rectangle(
                Point::new(ox + 2.0 * scale, oy + 2.0 * scale),
                Size::new(60.0 * scale, 60.0 * scale),
                (14.0 * scale).into(),
            );
            frame.fill(&outer, role::LOGO_TILE);
            frame.stroke(
                &outer,
                canvas::Stroke::default()
                    .with_color(role::LOGO_EDGE)
                    .with_width(2.0 * scale),
            );

            const CELLS: [(f32, f32, Color); 9] = [
                (10.0, 10.0, role::LOGO_CELLS[0]),
                (26.0, 10.0, role::LOGO_CELLS[1]),
                (42.0, 10.0, role::LOGO_CELLS[2]),
                (10.0, 26.0, role::LOGO_CELLS[1]),
                (26.0, 26.0, role::LOGO_CELLS[3]),
                (42.0, 26.0, role::LOGO_CELLS[4]),
                (10.0, 42.0, role::LOGO_CELLS[2]),
                (26.0, 42.0, role::LOGO_CELLS[4]),
                (42.0, 42.0, role::LOGO_CELLS[3]),
            ];
            let cell_size = Size::new(12.0 * scale, 12.0 * scale);
            let cell_radius = (3.0 * scale).into();
            for (x, y, fill) in CELLS {
                let rect = canvas::Path::rounded_rectangle(
                    Point::new(ox + x * scale, oy + y * scale),
                    cell_size,
                    cell_radius,
                );
                frame.fill(&rect, fill);
            }
        })]
    }
}

struct SvgScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> SvgScanner<'a> {
    fn new(d: &'a str) -> Self {
        Self {
            bytes: d.as_bytes(),
            pos: 0,
        }
    }

    fn skip_sep(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn next_cmd(&mut self) -> Option<u8> {
        self.skip_sep();
        let &b = self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            self.pos += 1;
            Some(b)
        } else {
            None
        }
    }

    fn has_number(&mut self) -> bool {
        self.skip_sep();
        match self.bytes.get(self.pos) {
            Some(&b) => b.is_ascii_digit() || b == b'.' || b == b'+' || b == b'-',
            None => false,
        }
    }

    fn next_num(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        let mut saw_dot = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            let exp_start = self.pos;
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b.is_ascii_digit() {
                    exp_digits = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if !exp_digits {
                self.pos = exp_start;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse::<f32>()
            .ok()
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_sep();
        match self.bytes.get(self.pos) {
            Some(b'0') => {
                self.pos += 1;
                Some(false)
            }
            Some(b'1') => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

/// Converts an SVG elliptical arc (W3C SVG 1.1 F.6.5 / F.6.6) into continuous cubic Beziers.
#[allow(clippy::too_many_arguments)]
fn push_svg_arc(
    b: &mut canvas::path::Builder,
    p0: (f32, f32),
    rx_in: f32,
    ry_in: f32,
    x_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    p1: (f32, f32),
    ox: f32,
    oy: f32,
    scale: f32,
) {
    let pt = |x: f32, y: f32| Point::new(ox + x * scale, oy + y * scale);
    if (p0.0 - p1.0).abs() < 1e-6 && (p0.1 - p1.1).abs() < 1e-6 {
        return;
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx < 1e-6 || ry < 1e-6 {
        b.line_to(pt(p1.0, p1.1));
        return;
    }

    let phi = x_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();

    let dx2 = (p0.0 - p1.0) * 0.5;
    let dy2 = (p0.1 - p1.1) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let denom = rx2 * y1p2 + ry2 * x1p2;
    let num = (rx2 * ry2 - denom).max(0.0);
    let coef = if denom > 1e-9 {
        (num / denom).sqrt()
    } else {
        0.0
    };
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let cxp = sign * coef * (rx * y1p / ry);
    let cyp = sign * coef * -(ry * x1p / rx);

    let cx = cos_phi * cxp - sin_phi * cyp + (p0.0 + p1.0) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (p0.1 + p1.1) * 0.5;

    let vec_angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt();
        let cos_val = if len > 1e-9 {
            (dot / len).clamp(-1.0, 1.0)
        } else {
            1.0
        };
        let ang = cos_val.acos();
        if ux * vy - uy * vx < 0.0 {
            -ang
        } else {
            ang
        }
    };

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += TAU;
    }

    let segments = (dtheta.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let delta = dtheta / (segments as f32);
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

    let map_pt = |ex: f32, ey: f32| -> (f32, f32) {
        let sx = rx * ex;
        let sy = ry * ey;
        (
            cos_phi * sx - sin_phi * sy + cx,
            sin_phi * sx + cos_phi * sy + cy,
        )
    };

    let mut t = theta1;
    for i in 0..segments {
        let t_next = if i + 1 == segments {
            theta1 + dtheta
        } else {
            t + delta
        };
        let (s1, c1) = t.sin_cos();
        let (s2, c2) = t_next.sin_cos();

        let c1_raw = map_pt(c1 - alpha * s1, s1 + alpha * c1);
        let c2_raw = map_pt(c2 + alpha * s2, s2 - alpha * c2);
        let end_raw = if i + 1 == segments {
            p1
        } else {
            map_pt(c2, s2)
        };

        b.bezier_curve_to(
            pt(c1_raw.0, c1_raw.1),
            pt(c2_raw.0, c2_raw.1),
            pt(end_raw.0, end_raw.1),
        );
        t = t_next;
    }
    let _ = PI;
}

fn build_svg_path(d: &str, ox: f32, oy: f32, scale: f32) -> canvas::Path {
    canvas::Path::new(|b| {
        let pt = |x: f32, y: f32| Point::new(ox + x * scale, oy + y * scale);
        let mut sc = SvgScanner::new(d);
        let mut cur = (0.0_f32, 0.0_f32);
        let mut start = (0.0_f32, 0.0_f32);
        let mut last_ctrl: Option<(f32, f32)> = None;
        let mut last_cmd = b' ';
        let mut active_cmd: Option<u8> = None;

        loop {
            let cmd = if let Some(c) = sc.next_cmd() {
                c
            } else if let Some(prev) = active_cmd {
                if sc.has_number() {
                    match prev {
                        b'M' => b'L',
                        b'm' => b'l',
                        other => other,
                    }
                } else {
                    break;
                }
            } else {
                break;
            };

            active_cmd = Some(cmd);
            match cmd {
                b'M' | b'm' => {
                    let (Some(x), Some(y)) = (sc.next_num(), sc.next_num()) else {
                        break;
                    };
                    let next = if cmd == b'm' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    b.move_to(pt(next.0, next.1));
                    cur = next;
                    start = next;
                    last_ctrl = None;
                }
                b'L' | b'l' => {
                    let (Some(x), Some(y)) = (sc.next_num(), sc.next_num()) else {
                        break;
                    };
                    let next = if cmd == b'l' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    b.line_to(pt(next.0, next.1));
                    cur = next;
                    last_ctrl = None;
                }
                b'H' | b'h' => {
                    let Some(x) = sc.next_num() else { break };
                    let nx = if cmd == b'h' { cur.0 + x } else { x };
                    cur = (nx, cur.1);
                    b.line_to(pt(cur.0, cur.1));
                    last_ctrl = None;
                }
                b'V' | b'v' => {
                    let Some(y) = sc.next_num() else { break };
                    let ny = if cmd == b'v' { cur.1 + y } else { y };
                    cur = (cur.0, ny);
                    b.line_to(pt(cur.0, cur.1));
                    last_ctrl = None;
                }
                b'C' | b'c' => {
                    let (
                        Some(x1),
                        Some(y1),
                        Some(x2),
                        Some(y2),
                        Some(x),
                        Some(y),
                    ) = (
                        sc.next_num(),
                        sc.next_num(),
                        sc.next_num(),
                        sc.next_num(),
                        sc.next_num(),
                        sc.next_num(),
                    )
                    else {
                        break;
                    };
                    let rel = cmd == b'c';
                    let c1 = if rel { (cur.0 + x1, cur.1 + y1) } else { (x1, y1) };
                    let c2 = if rel { (cur.0 + x2, cur.1 + y2) } else { (x2, y2) };
                    let end = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                    b.bezier_curve_to(pt(c1.0, c1.1), pt(c2.0, c2.1), pt(end.0, end.1));
                    last_ctrl = Some(c2);
                    cur = end;
                }
                b'S' | b's' => {
                    let (Some(x2), Some(y2), Some(x), Some(y)) =
                        (sc.next_num(), sc.next_num(), sc.next_num(), sc.next_num())
                    else {
                        break;
                    };
                    let c1 = if matches!(last_cmd, b'C' | b'c' | b'S' | b's') {
                        if let Some(prev) = last_ctrl {
                            (2.0 * cur.0 - prev.0, 2.0 * cur.1 - prev.1)
                        } else {
                            cur
                        }
                    } else {
                        cur
                    };
                    let rel = cmd == b's';
                    let c2 = if rel { (cur.0 + x2, cur.1 + y2) } else { (x2, y2) };
                    let end = if rel { (cur.0 + x, cur.1 + y) } else { (x, y) };
                    b.bezier_curve_to(pt(c1.0, c1.1), pt(c2.0, c2.1), pt(end.0, end.1));
                    last_ctrl = Some(c2);
                    cur = end;
                }
                b'A' | b'a' => {
                    let (
                        Some(rx),
                        Some(ry),
                        Some(x_rot),
                        Some(large_arc),
                        Some(sweep),
                        Some(x),
                        Some(y),
                    ) = (
                        sc.next_num(),
                        sc.next_num(),
                        sc.next_num(),
                        sc.next_flag(),
                        sc.next_flag(),
                        sc.next_num(),
                        sc.next_num(),
                    )
                    else {
                        break;
                    };
                    let end = if cmd == b'a' {
                        (cur.0 + x, cur.1 + y)
                    } else {
                        (x, y)
                    };
                    push_svg_arc(
                        b, cur, rx, ry, x_rot, large_arc, sweep, end, ox, oy, scale,
                    );
                    cur = end;
                    last_ctrl = None;
                }
                b'Z' | b'z' => {
                    b.close();
                    cur = start;
                    last_ctrl = None;
                    active_cmd = None;
                }
                _ => break,
            }
            last_cmd = cmd;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Element;
    use iced_runtime::core::renderer::Headless as _;
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[test]
    fn step_icon_conversions_map_all_steps() {
        assert_eq!(StepIconKind::from_step(StepId::Sync), StepIconKind::Sync);
        assert_eq!(StepIconKind::from_step(StepId::Repo), StepIconKind::Repo);
        assert_eq!(StepIconKind::from_step(StepId::Paint), StepIconKind::Paint);
        assert_eq!(
            StepIconKind::from_step(StepId::Commits),
            StepIconKind::Commits
        );
        assert_eq!(StepIconKind::from_step(StepId::Push), StepIconKind::Push);

        assert_eq!(IconKind::from_step(StepId::Sync), IconKind::Sync);
        assert_eq!(IconKind::from_step(StepId::Repo), IconKind::Repo);
        assert_eq!(IconKind::from_step(StepId::Paint), IconKind::Paint);
        assert_eq!(IconKind::from_step(StepId::Commits), IconKind::Commits);
        assert_eq!(IconKind::from_step(StepId::Push), IconKind::Push);
    }

    #[test]
    fn headless_tiny_skia_renders_all_21_icons_without_panic() {
        crate::theme::register_bundled_fonts_for_test();
        let all_icons = [
            IconKind::Sync,
            IconKind::Repo,
            IconKind::Paint,
            IconKind::Commits,
            IconKind::Push,
            IconKind::Check,
            IconKind::Alert,
            IconKind::GitHub,
            IconKind::Folder,
            IconKind::ReducedMotion,
            IconKind::Help,
            IconKind::Close,
            IconKind::Refresh,
            IconKind::Schedule,
            IconKind::Undo,
            IconKind::WarningTriangle,
            IconKind::MagicWand,
            IconKind::CloudUpload,
            IconKind::ChevronDown,
            IconKind::ChevronUp,
        ];

        let mut renderer = crate::theme::test_renderer(13.0);
        let theme = crate::theme::dark_theme();
        let bg = crate::theme::role::BACKDROP_BASE;

        let render_one = |renderer: &mut iced::Renderer, elem: Element<'_, ()>| {
            let size = Size::new(24.0, 24.0);
            let mut ui = UserInterface::build(elem, size, Cache::new(), renderer);
            ui.draw(
                renderer,
                &theme,
                &iced_runtime::core::renderer::Style {
                    text_color: crate::theme::role::LABEL,
                },
                iced::mouse::Cursor::Unavailable,
            );
            let rgba = renderer.screenshot(iced::Size::new(24, 24), 1.0, bg);
            let (chunks, _) = rgba.as_chunks::<4>();
            assert!(
                chunks.iter().any(|px| {
                    let c = bg.into_rgba8();
                    px[0] != c[0] || px[1] != c[1] || px[2] != c[2]
                }),
                "rendered icon produced only background pixels"
            );
        };

        for kind in all_icons {
            render_one(
                &mut renderer,
                icon(kind, 24.0, crate::theme::role::LABEL),
            );
        }
        render_one(&mut renderer, brand_icon(24.0));
    }
}
