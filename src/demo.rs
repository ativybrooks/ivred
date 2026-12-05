//! Scripted demo for the README GIF. Harness builds only (`--features harness`),
//! so it never exists in release builds.
//!
//! `ivred --demo <image> <frames_dir>` plays a fixed sequence on the image:
//! it is dropped on the window, OCR runs, one match is unticked and ticked
//! again, Show original hides the boxes for a moment, then Export saves a
//! copy. Input is injected as real egui events
//! (pointer moves, clicks, a file drop), so the app runs its normal code
//! paths. Time is virtual (15 fps), and every frame is saved with egui's own
//! screenshot command into `<frames_dir>/frame_NNNN.png`; exports go to
//! `<frames_dir>/export/`. `tools/make_demo_gif.py` drives all of this.

use eframe::egui::{
    self, Color32, ColorImage, Event, HoveredFile, Id, LayerId, Order, PointerButton, Pos2, RawInput, Rect, Shape,
    Stroke, Vec2, ViewportCommand,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

pub const FPS: f64 = 15.0;
/// Size of the captured frames, in physical pixels.
/// Wide enough for the toolbar's labels; the GIF is scaled down to 900.
const SIZE: Vec2 = Vec2::new(1100.0, 680.0);

/// Widgets the script points at; the app records their rects each frame.
pub const EXPORT: &str = "export";
pub const FIRST_ITEM: &str = "first-item";
pub const ORIGINAL: &str = "show-original";

/// Remembers where a widget is, for the script to move the pointer there.
pub fn mark(ctx: &egui::Context, key: &'static str, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(("ivred-demo", key)), rect));
}

fn marked(ctx: &egui::Context, key: &'static str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(Id::unique(("ivred-demo", key))))
}

#[derive(Clone, Copy)]
enum Target {
    /// Fraction of the window size.
    At(f32, f32),
    Widget(&'static str),
}

#[derive(Clone, Copy)]
enum Step {
    Wait(f64),
    Move(Target, f64),
    Click,
    HoverFile(bool),
    DropFile,
    /// Lets the app take the OCR result; lasts until it has.
    FinishOcr,
    /// Lasts until the export (with its output check) is done; not
    /// recorded, like the wait for OCR.
    FinishExport,
    End,
}

/// The script. OCR is held back until `FinishOcr`, so the spinner shows for a
/// fixed time whatever the machine's speed.
const SCRIPT: &[Step] = &[
    Step::Wait(0.6),
    Step::Move(Target::At(0.45, 0.42), 0.6),
    Step::HoverFile(true),
    Step::Wait(0.5),
    Step::DropFile,
    Step::HoverFile(false),
    Step::Wait(1.4),
    Step::FinishOcr,
    Step::Wait(1.6),
    Step::Move(Target::Widget(FIRST_ITEM), 0.9),
    Step::Wait(0.2),
    Step::Click,
    Step::Wait(1.6),
    Step::Click,
    Step::Wait(1.0),
    Step::Move(Target::Widget(ORIGINAL), 0.9),
    Step::Wait(0.2),
    Step::Click,
    Step::Wait(1.6),
    Step::Click,
    Step::Wait(0.8),
    Step::Move(Target::Widget(EXPORT), 0.9),
    Step::Wait(0.2),
    Step::Click,
    Step::Wait(0.8),
    Step::FinishExport,
    Step::Move(Target::At(0.52, 0.62), 0.6),
    Step::Wait(2.0),
    Step::End,
];

#[derive(Debug)]
struct DemoFile(PathBuf);

impl egui::DroppedFile for DemoFile {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

pub struct Demo {
    image: PathBuf,
    export_dir: PathBuf,
    /// Frames captured so far: the virtual clock.
    frame: u64,
    /// Render passes spent waiting for the window to reach `SIZE`.
    warmup: u32,
    step: usize,
    step_start: u64,
    move_from: Pos2,
    pointer: Pos2,
    hovering: bool,
    release_next: bool,
    last_click: Option<u64>,
    ocr_allowed: bool,
    ocr_done: bool,
    exporting: bool,
    /// Whether this pass is recorded (false while warming up or waiting for OCR).
    capture: bool,
    closing: Option<u32>,
    tx: Option<mpsc::Sender<(u64, Arc<ColorImage>)>>,
    writer: Option<JoinHandle<()>>,
}

impl Demo {
    /// `Some` when the command line is `--demo <image> <frames_dir>`.
    pub fn from_args() -> Option<Self> {
        let args: Vec<_> = std::env::args_os().collect();
        if args.get(1).is_none_or(|a| a != "--demo") {
            return None;
        }
        let (Some(image), Some(frames)) = (args.get(2), args.get(3)) else {
            eprintln!("usage: ivred --demo <image> <frames_dir>");
            std::process::exit(2);
        };
        let image = std::path::absolute(image).expect("valid image path");
        let frames = PathBuf::from(frames);
        let export_dir = frames.join("export");
        std::fs::create_dir_all(&export_dir).expect("create frames dir");

        let (tx, rx) = mpsc::channel::<(u64, Arc<ColorImage>)>();
        let writer = std::thread::spawn(move || {
            for (n, img) in rx {
                let [w, h] = img.resolution();
                let buf = image::RgbaImage::from_raw(w as u32, h as u32, img.as_raw().to_vec()).expect("frame size");
                buf.save(frames.join(format!("frame_{n:04}.png"))).expect("write frame");
            }
        });
        Some(Self {
            image,
            export_dir,
            frame: 0,
            warmup: 0,
            step: 0,
            step_start: 0,
            move_from: Pos2::new(SIZE.x * 0.8, SIZE.y * 0.85),
            pointer: Pos2::new(SIZE.x * 0.8, SIZE.y * 0.85),
            hovering: false,
            release_next: false,
            last_click: None,
            ocr_allowed: false,
            ocr_done: false,
            exporting: false,
            capture: false,
            closing: None,
            tx: Some(tx),
            writer: Some(writer),
        })
    }

    pub fn export_dir(&self) -> &Path {
        &self.export_dir
    }

    pub fn ocr_allowed(&self) -> bool {
        self.ocr_allowed
    }

    fn elapsed(&self) -> f64 {
        (self.frame - self.step_start) as f64 / FPS
    }

    fn next_step(&mut self) {
        self.step += 1;
        self.step_start = self.frame;
        self.move_from = self.pointer;
    }

    fn resolve(ctx: &egui::Context, t: Target) -> Option<Pos2> {
        match t {
            Target::At(x, y) => Some(Pos2::new(SIZE.x * x, SIZE.y * y)),
            Target::Widget(key) => marked(ctx, key).map(|r| r.center()),
        }
    }

    /// Replaces the real input of this pass with the script's.
    pub fn input(&mut self, ctx: &egui::Context, raw: &mut RawInput) {
        raw.events.clear();
        raw.hovered_files.clear();
        raw.dropped_files.clear();
        raw.time = Some(self.frame as f64 / FPS);
        raw.predicted_dt = (1.0 / FPS) as f32;
        self.capture = false;

        if let Some(n) = &mut self.closing {
            *n += 1;
            if *n > 4 {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            return;
        }
        // Physical pixels = points, so frames come out exactly SIZE.
        let native = ctx.native_pixels_per_point().unwrap_or(1.0);
        if self.warmup < 200 && (ctx.content_rect().size() - SIZE).length() > 0.5 {
            ctx.set_zoom_factor(1.0 / native);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZE));
            self.warmup += 1;
            return;
        }

        if self.release_next {
            self.release_next = false;
            raw.events.push(button(self.pointer, false));
        }
        loop {
            let Some(&step) = SCRIPT.get(self.step) else { return };
            match step {
                Step::Wait(secs) if self.elapsed() < secs => break,
                Step::Wait(_) => self.next_step(),
                Step::Move(target, secs) => {
                    let to = Self::resolve(ctx, target).unwrap_or(self.pointer);
                    let t = (self.elapsed() / secs).min(1.0) as f32;
                    let ease = t * t * (3.0 - 2.0 * t);
                    self.pointer = self.move_from.lerp(to, ease);
                    if t < 1.0 {
                        break;
                    }
                    self.next_step();
                }
                Step::Click => {
                    raw.events.push(button(self.pointer, true));
                    self.release_next = true;
                    self.last_click = Some(self.frame);
                    self.next_step();
                    break;
                }
                Step::HoverFile(on) => {
                    self.hovering = on;
                    self.next_step();
                }
                Step::DropFile => {
                    raw.dropped_files.push(Arc::new(DemoFile(self.image.clone())));
                    self.next_step();
                }
                Step::FinishOcr => {
                    self.ocr_allowed = true;
                    if !self.ocr_done {
                        // Not recorded: the clock stops until the result is in.
                        raw.events.push(Event::PointerMoved(self.pointer));
                        ctx.request_repaint();
                        return;
                    }
                    self.next_step();
                }
                Step::FinishExport => {
                    if self.exporting {
                        raw.events.push(Event::PointerMoved(self.pointer));
                        ctx.request_repaint();
                        return;
                    }
                    self.next_step();
                }
                Step::End => {
                    self.closing = Some(0);
                    return;
                }
            }
        }
        raw.events.insert(0, Event::PointerMoved(self.pointer));
        if self.hovering {
            raw.hovered_files.push(HoveredFile { path: Some(self.image.clone()), mime: String::new() });
        }
        self.capture = true;
    }

    /// Draws the pointer (screenshots never include the real one) and records
    /// the frame.
    pub fn after_frame(&mut self, ctx: &egui::Context, ocr_done: bool, exporting: bool) {
        self.ocr_done = ocr_done;
        self.exporting = exporting;
        ctx.request_repaint();
        if !self.capture {
            return;
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("ivred-demo-pointer")));
        if let Some(at) = self.last_click {
            let age = (self.frame - at) as f32;
            if age < 6.0 {
                let alpha = (1.0 - age / 6.0) * 0.8;
                painter.circle_stroke(
                    self.pointer,
                    6.0 + age * 3.0,
                    Stroke::new(2.0, Color32::from_rgb(229, 72, 77).gamma_multiply(alpha)),
                );
            }
        }
        painter.add(cursor(self.pointer));

        let (n, tx) = (self.frame, self.tx.clone());
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
            if let Some(tx) = tx {
                let _ = tx.send((n, img));
            }
        })));
        self.frame += 1;
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        println!("demo: {} frames", self.frame);
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

/// A standard arrow pointer with its tip at `tip`. The outline is concave, so
/// it is filled as three convex pieces and stroked once.
fn cursor(tip: Pos2) -> Shape {
    let p = |x: f32, y: f32| tip + Vec2::new(x, y);
    let fill = |pts: Vec<Pos2>| Shape::convex_polygon(pts, Color32::WHITE, Stroke::NONE);
    Shape::Vec(vec![
        fill(vec![p(0.0, 0.0), p(0.0, 17.0), p(4.5, 13.0)]),
        fill(vec![p(0.0, 0.0), p(4.5, 13.0), p(12.5, 12.0)]),
        fill(vec![p(4.5, 13.0), p(7.5, 19.5), p(10.0, 18.5), p(7.0, 12.0)]),
        Shape::closed_line(
            vec![p(0.0, 0.0), p(0.0, 17.0), p(4.5, 13.0), p(7.5, 19.5), p(10.0, 18.5), p(7.0, 12.0), p(12.5, 12.0)],
            Stroke::new(1.2, Color32::BLACK),
        ),
    ])
}
