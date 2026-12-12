//! Measure process start and resize through native renderer readback.
//! Usage: `paint_resize_benchmark FILE FIRST_HEADING [RESIZE_COUNT]`
use eframe::egui;
use fast_markdown_viewer::{
    app::{InitialState, ViewerApp},
    appearance::ThemeChoice,
    fonts, graphics, network,
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

const START_WIDTH: f32 = 900.0;
const NARROW_WIDTH: f32 = 680.0;
const HEIGHT: f32 = 700.0;
const SETTLE: Duration = Duration::from_millis(250);
const POLL: Duration = Duration::from_millis(10);

fn main() -> eframe::Result {
    let started = Instant::now();
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().expect("expected fixture path"));
    let marker = args
        .next()
        .expect("expected first heading")
        .into_string()
        .expect("first heading must be UTF-8");
    let resize_count = args.next().map_or(6, |arg| {
        arg.to_str().unwrap().parse().expect("invalid resize count")
    });
    assert!(args.next().is_none(), "unexpected arguments");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FastMarkdownViewer render benchmark")
            .with_inner_size([START_WIDTH, HEIGHT])
            .with_active(false)
            .with_visible(false)
            .with_taskbar(false),
        persist_window: false,
        ..Default::default()
    };
    graphics::run_native(
        "FastMarkdownViewer render benchmark",
        options,
        Box::new(move |creation| {
            let context = &creation.egui_ctx;
            fonts::install(context);
            network::install(context);
            ThemeChoice::default().apply(context);
            context.all_styles_mut(|style| {
                style.spacing.item_spacing.y = 7.0;
                style.visuals.selection.stroke.width = 1.0;
            });
            Ok(Box::new(Benchmark {
                viewer: ViewerApp::new(InitialState::Path(path)),
                marker,
                resize_count,
                completed: 0,
                stage: Stage::Render {
                    started,
                    width: START_WIDTH,
                },
            }))
        }),
    )
}

struct Benchmark {
    viewer: ViewerApp,
    marker: String,
    resize_count: usize,
    completed: usize,
    stage: Stage,
}

enum Stage {
    Render { started: Instant, width: f32 },
    Readback(Receiver<Sample>),
    Cooldown(Instant),
}

struct Sample {
    elapsed: Duration,
    layout: Duration,
    width: f32,
    pixels: [usize; 2],
}

impl eframe::App for Benchmark {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let layout_started = Instant::now();
        self.viewer.show(ui);
        let layout = layout_started.elapsed();
        let context = ui.ctx();
        match &self.stage {
            Stage::Render { started, width } => {
                let rect = context.viewport_rect();
                if (rect.width() - width).abs() <= 2.0
                    && let Some(marker) = painted_marker(ui, &self.marker)
                {
                    let (send, receive) = mpsc::channel();
                    let started = *started;
                    let scale = context.pixels_per_point();
                    let repaint = context.clone();
                    let width = rect.width();
                    context.request_screenshot(move |image| {
                        let elapsed = started.elapsed();
                        assert!(
                            contains_ink(&image, marker, scale),
                            "readback has no heading pixels"
                        );
                        send.send(Sample {
                            elapsed,
                            layout,
                            width,
                            pixels: image.size,
                        })
                        .unwrap();
                        repaint.request_repaint();
                    });
                    self.stage = Stage::Readback(receive);
                }
            }
            Stage::Readback(receive) => {
                if let Ok(sample) = receive.try_recv() {
                    self.record(&sample);
                    if self.completed > self.resize_count {
                        context.send_viewport_cmd(egui::ViewportCommand::Close);
                        return;
                    }
                    self.stage = Stage::Cooldown(Instant::now() + SETTLE);
                }
            }
            Stage::Cooldown(until) if Instant::now() >= *until => {
                let width = if self.completed % 2 == 1 {
                    NARROW_WIDTH
                } else {
                    START_WIDTH
                };
                self.stage = Stage::Render {
                    started: Instant::now(),
                    width,
                };
                context
                    .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(width, HEIGHT)));
            }
            Stage::Cooldown(_) => {}
        }
        context.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        context.request_repaint_after(POLL);
    }
}

impl Benchmark {
    fn record(&mut self, sample: &Sample) {
        let operation = if self.completed == 0 {
            "first_paint"
        } else {
            "resize"
        };
        println!(
            "PAINT,{operation},{},{:.1},{:.3},{:.3},{},{}",
            self.completed,
            sample.width,
            sample.elapsed.as_secs_f64() * 1000.0,
            sample.layout.as_secs_f64() * 1000.0,
            sample.pixels[0],
            sample.pixels[1]
        );
        self.completed += 1;
    }
}

fn painted_marker(ui: &egui::Ui, marker: &str) -> Option<egui::Rect> {
    ui.ctx().graphics(|layers| {
        layers.get(ui.layer_id())?.all_entries().find_map(|entry| {
            if let egui::Shape::Text(text) = &entry.shape
                && text.galley.text() == marker
            {
                let bounds = text.galley.rect.translate(text.pos.to_vec2());
                if entry.clip_rect.contains_rect(bounds) {
                    return Some(bounds);
                }
            }
            None
        })
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn contains_ink(image: &egui::ColorImage, logical: egui::Rect, scale: f32) -> bool {
    let left = (logical.left() * scale).max(0.0) as usize;
    let right = ((logical.right() * scale).ceil() as usize).min(image.width());
    let top = (logical.top() * scale).max(0.0) as usize;
    let bottom = ((logical.bottom() * scale).ceil() as usize).min(image.height());
    if left >= right || top >= bottom {
        return false;
    }
    let reference = image[(left, top)];
    (top..bottom).any(|y| (left..right).any(|x| image[(x, y)] != reference))
}
