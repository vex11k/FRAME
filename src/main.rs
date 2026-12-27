#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod tray;
mod hotkey;
mod launch;
mod setup;
mod amd;
mod cpu;
mod settings;
mod fps;
mod monitoring;

use eframe::egui;

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub static THEME: AtomicUsize = AtomicUsize::new(0);
pub static ACCENT: AtomicUsize = AtomicUsize::new(0);
pub const THEMES: [&str; 3] = ["Midnight", "Black", "Light"];
pub const ACCENTS: [&str; 5] = ["Green", "Blue", "Violet", "Orange", "Pink"];

// Background, sidebar, card, control, text, muted text, border.
const PALETTES: [[u32; 7]; 3] = [
    [0x10141B, 0x151A22, 0x1A202A, 0x252D39, 0xEEF2F6, 0x93A0AF, 0x2A323E],
    [0x000000, 0x08090A, 0x101113, 0x1C1E21, 0xF2F2F2, 0x94979C, 0x25272B],
    [0xF2F4F7, 0xE8EBF0, 0xFFFFFF, 0xE9ECF2, 0x17202B, 0x556070, 0xD3D8E0],
];
// One shade for dark themes, a deeper one for Light.
const SHADES: [(u32, u32); 5] = [
    (0x55DC8C, 0x0F7A45), (0x5AAEFF, 0x1463C6), (0xB197FF, 0x6B46D9),
    (0xFFA45C, 0xB04E00), (0xFF7FB6, 0xB92568),
];

fn hex(v: u32) -> egui::Color32 {
    egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn colour(i: usize) -> egui::Color32 { hex(PALETTES[THEME.load(Relaxed) % 3][i]) }
fn bg() -> egui::Color32 { colour(0) }
fn sidebar() -> egui::Color32 { colour(1) }
fn card() -> egui::Color32 { colour(2) }
fn control() -> egui::Color32 { colour(3) }
fn ink() -> egui::Color32 { colour(4) }
fn muted() -> egui::Color32 { colour(5) }
fn border() -> egui::Color32 { colour(6) }
fn shade(i: usize, light: bool) -> egui::Color32 {
    let (dark, deep) = SHADES[i % 5];
    hex(if light { deep } else { dark })
}
fn accent() -> egui::Color32 { shade(ACCENT.load(Relaxed), THEME.load(Relaxed) == 2) }
fn tint() -> egui::Color32 { card().lerp_to_gamma(accent(), 0.16) }

fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}
fn heading(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text).font(bold(size)).color(ink())
}
fn note(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).size(12.5).color(muted())
}

/// Uses Windows' own Segoe UI, with egui's font as the fallback.
fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut bold = fonts.families[&egui::FontFamily::Proportional].clone();
    for (name, file) in [("ui", "segoeui.ttf"), ("ui-bold", "seguisb.ttf")] {
        let Ok(bytes) = std::fs::read(format!("{windows}\\Fonts\\{file}")) else { continue };
        fonts.font_data.insert(name.into(), egui::FontData::from_owned(bytes).into());
        if name == "ui" {
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, name.into());
        } else {
            bold.insert(0, name.into());
        }
    }
    fonts.families.insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
}

fn apply_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.visuals = if THEME.load(Relaxed) == 2 { egui::Visuals::light() } else { egui::Visuals::dark() };
        let v = &mut s.visuals;
        v.override_text_color = Some(ink());
        v.panel_fill = bg();
        v.window_fill = card();
        v.extreme_bg_color = control();
        v.selection.bg_fill = tint();
        v.selection.stroke.color = accent();
        v.slider_trailing_fill = true;
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered,
            &mut v.widgets.active, &mut v.widgets.open]
        {
            w.corner_radius = 8.0.into();
            w.bg_fill = control();
            w.weak_bg_fill = control();
            w.bg_stroke = egui::Stroke::new(1.0, border());
        }
        v.widgets.hovered.bg_stroke.color = accent();
        s.spacing.item_spacing = egui::vec2(10.0, 10.0);
        s.spacing.button_padding = egui::vec2(12.0, 7.0);
    });
}

// Gap between the overlay and the edge of the usable screen.
const OVERLAY_MARGIN: f32 = 16.0;

struct Module {
    group: &'static str,
    name: &'static str,
    placeholder: &'static str,
    widest: &'static str,
    default_on: bool,
}

const MODULE_COUNT: usize = 24;
// Longer overlays wrap onto another row.
const MODULES_PER_ROW: usize = 8;
const GRAPH_WIDTH: f32 = 90.0;

#[rustfmt::skip]
const MODULES: [Module; MODULE_COUNT] = [
    Module { group: "FPS", name: "FPS", placeholder: "--", widest: "000", default_on: true },
    Module { group: "FPS", name: "AVG FPS", placeholder: "--", widest: "000", default_on: false },
    Module { group: "FPS", name: "MIN FPS", placeholder: "--", widest: "000", default_on: false },
    Module { group: "FPS", name: "MAX FPS", placeholder: "--", widest: "000", default_on: false },
    Module { group: "FPS", name: "1% LOW", placeholder: "--", widest: "000", default_on: false },
    Module { group: "FPS", name: "0.1% LOW", placeholder: "--", widest: "000", default_on: false },
    Module { group: "FPS", name: "FRAME TIME", placeholder: "-- ms", widest: "00.0 ms", default_on: false },
    Module { group: "FPS", name: "FRAME GRAPH", placeholder: "", widest: "", default_on: false },
    Module { group: "CPU", name: "CPU", placeholder: "--%", widest: "100%", default_on: true },
    Module { group: "CPU", name: "CPU TEMP", placeholder: "--°C", widest: "100°C", default_on: false },
    Module { group: "CPU", name: "CPU CLOCK", placeholder: "-- GHz", widest: "0.00 GHz", default_on: false },
    Module { group: "CPU", name: "CPU POWER", placeholder: "-- W", widest: "000 W", default_on: false },
    Module { group: "GPU", name: "GPU", placeholder: "--%", widest: "100%", default_on: true },
    Module { group: "GPU", name: "GPU TEMP", placeholder: "--°C", widest: "100°C", default_on: false },
    Module { group: "GPU", name: "HOTSPOT", placeholder: "--°C", widest: "100°C", default_on: false },
    Module { group: "GPU", name: "GPU CLOCK", placeholder: "-- MHz", widest: "0000 MHz", default_on: false },
    Module { group: "GPU", name: "GPU POWER", placeholder: "-- W", widest: "000 W", default_on: false },
    Module { group: "GPU", name: "GPU FAN", placeholder: "-- RPM", widest: "0000 RPM", default_on: false },
    Module { group: "GPU", name: "VRAM", placeholder: "-- GB", widest: "00.0 GB", default_on: false },
    Module { group: "MEMORY", name: "RAM", placeholder: "--%", widest: "100%", default_on: true },
    Module { group: "NETWORK", name: "PING", placeholder: "--", widest: "999", default_on: true },
    Module { group: "NETWORK", name: "LOSS", placeholder: "--%", widest: "100%", default_on: false },
    Module { group: "NETWORK", name: "DOWN", placeholder: "-- Mbps", widest: "0000 Mbps", default_on: false },
    Module { group: "NETWORK", name: "UP", placeholder: "-- Mbps", widest: "0000 Mbps", default_on: false },
];

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Overview,
    Overlay,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum Position {
    TopLeft,
    TopMiddle,
    TopRight,
    MiddleLeft,
    MiddleRight,
    BottomLeft,
    BottomMiddle,
    BottomRight,
}

impl Position {
    fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::TopMiddle => "Top middle",
            Self::TopRight => "Top right",
            Self::MiddleLeft => "Middle left",
            Self::MiddleRight => "Middle right",
            Self::BottomLeft => "Bottom left",
            Self::BottomMiddle => "Bottom middle",
            Self::BottomRight => "Bottom right",
        }
    }

    /// `area` is the part of the screen not covered by the taskbar.
    fn coordinates(self, area: egui::Rect, size: egui::Vec2) -> egui::Pos2 {
        let x = match self {
            Self::TopLeft | Self::MiddleLeft | Self::BottomLeft => area.left() + OVERLAY_MARGIN,
            Self::TopMiddle | Self::BottomMiddle => area.center().x - size.x / 2.0,
            Self::TopRight | Self::MiddleRight | Self::BottomRight => {
                area.right() - size.x - OVERLAY_MARGIN
            }
        };

        let y = match self {
            Self::TopLeft | Self::TopMiddle | Self::TopRight => area.top() + OVERLAY_MARGIN,
            Self::MiddleLeft | Self::MiddleRight => area.center().y - size.y / 2.0,
            Self::BottomLeft | Self::BottomMiddle | Self::BottomRight => {
                area.bottom() - size.y - OVERLAY_MARGIN
            }
        };

        egui::pos2(x, y)
    }
}

/// The primary monitor's usable area (screen minus taskbar), from Windows.
#[cfg(windows)]
fn work_area(pixels_per_point: f32) -> Option<egui::Rect> {
    #[repr(C)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(
            action: u32,
            param: u32,
            data: *mut std::ffi::c_void,
            flags: u32,
        ) -> i32;
    }

    const SPI_GETWORKAREA: u32 = 0x0030;

    let mut r = WinRect { left: 0, top: 0, right: 0, bottom: 0 };

    // SAFETY: SPI_GETWORKAREA writes one RECT into the pointer we pass.
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0) };

    (ok != 0).then(|| {
        egui::Rect::from_min_max(
            egui::pos2(r.left as f32, r.top as f32) / pixels_per_point,
            egui::pos2(r.right as f32, r.bottom as f32) / pixels_per_point,
        )
    })
}

#[cfg(not(windows))]
fn work_area(_pixels_per_point: f32) -> Option<egui::Rect> {
    None
}

/// Measured overlay contents. The real overlay and the preview both use this.
struct OverlayLayout {
    size: egui::Vec2,
    cells: Vec<Cell>,
    opacity: f32,
    graph: Vec<f32>,
}

struct Cell {
    module: usize,
    size: egui::Vec2,
    offset: egui::Vec2, // top centre of the cell
    label: std::sync::Arc<egui::Galley>,
    value: Option<std::sync::Arc<egui::Galley>>, // None for the graph
    value_height: f32,
}

impl OverlayLayout {
    fn paint(&self, painter: &egui::Painter, origin: egui::Pos2) {
        let alpha = (self.opacity * 255.0).round() as u8;
        painter.rect(
            egui::Rect::from_min_size(origin, self.size),
            12.0,
            egui::Color32::from_rgba_unmultiplied(10, 12, 16, alpha),
            egui::Stroke::new(1.0, egui::Color32::from_white_alpha(28)),
            egui::StrokeKind::Inside,
        );

        for cell in &self.cells {
            let top = origin + cell.offset;
            let below = top + egui::vec2(0.0, cell.label.size().y);
            painter.galley(
                top - egui::vec2(cell.label.size().x / 2.0, 0.0),
                cell.label.clone(),
                egui::Color32::from_gray(190),
            );

            match &cell.value {
                Some(value) => {
                    painter.galley(
                        below - egui::vec2(value.size().x / 2.0, 0.0),
                        value.clone(),
                        egui::Color32::WHITE,
                    );
                }
                // Empty graph box: there are no frame times to plot yet.
                None => {
                    let graph = egui::Rect::from_min_size(
                        below - egui::vec2(GRAPH_WIDTH / 2.0, -2.0),
                        egui::vec2(GRAPH_WIDTH, cell.value_height - 4.0),
                    );
                    painter.rect_stroke(
                        graph,
                        3.0,
                        egui::Stroke::new(1.0, egui::Color32::from_white_alpha(40)),
                        egui::StrokeKind::Inside,
                    );

                    // Taller means slower. The top is 33 ms or the worst spike.
                    let top_ms = self.graph.iter().copied().fold(33.3, f32::max);
                    let step = graph.width() / 119.0;
                    let points: Vec<egui::Pos2> = self
                        .graph
                        .iter()
                        .enumerate()
                        .map(|(i, ms)| {
                            egui::pos2(
                                graph.left() + i as f32 * step,
                                graph.bottom() - ms / top_ms * graph.height(),
                            )
                        })
                        .collect();
                    painter.line(points, egui::Stroke::new(1.0, shade(ACCENT.load(Relaxed), false)));
                }
            }
        }
    }
}

/// The text shown for a module. Unconnected ones keep their placeholder.
fn reading(module: &Module, r: &monitoring::Readings, f: &fps::Fps) -> String {
    let whole = |v: Option<f32>| v.map(|v| format!("{v:.0}"));
    let value = match module.name {
        "FPS" => whole(f.current),
        "AVG FPS" => whole(f.average),
        "MIN FPS" => whole(f.min),
        "MAX FPS" => whole(f.max),
        "1% LOW" => whole(f.low_1),
        "0.1% LOW" => whole(f.low_01),
        "FRAME TIME" => f.frame_time.map(|v| format!("{v:.1} ms")),
        "GPU" => r.gpu_percent.map(|v| format!("{v:.0}%")),
        "GPU TEMP" => r.gpu_temp_c.map(|v| format!("{v:.0}°C")),
        "GPU CLOCK" => r.gpu_clock_mhz.map(|v| format!("{v:.0} MHz")),
        "GPU FAN" => r.gpu_fan_rpm.map(|v| format!("{v} RPM")),
        "VRAM" => r.vram_used_gb.map(|v| format!("{v:.1} GB")),
        "GPU POWER" => r.gpu_power_w.map(|v| format!("{v:.0} W")),
        "HOTSPOT" => r.gpu_hotspot_c.map(|v| format!("{v:.0}\u{00B0}C")),
        "CPU TEMP" => r.cpu_temp_c.map(|v| format!("{v:.0}\u{00B0}C")),
        "CPU POWER" => r.cpu_power_w.map(|v| format!("{v:.0} W")),
        "CPU CLOCK" => r.cpu_clock_ghz.map(|v| format!("{v:.2} GHz")),
        "CPU" => r.cpu_percent.map(|v| format!("{v:.0}%")),
        "RAM" => r.ram_percent.map(|v| format!("{v:.0}%")),
        "PING" => r.ping_ms.map(|v| format!("{v}")),
        "LOSS" => r.loss_percent.map(|v| format!("{v:.0}%")),
        "DOWN" => r.down_mbps.map(|v| format!("{v:.1} Mbps")),
        "UP" => r.up_mbps.map(|v| format!("{v:.1} Mbps")),
        _ => None,
    };
    value.unwrap_or_else(|| module.placeholder.to_owned())
}

/// Clearer names for the picker than the short ones on the overlay.
fn picker_name(name: &str) -> &str {
    match name {
        "FPS" => "Current FPS",
        "AVG FPS" => "Average FPS",
        "MIN FPS" => "Minimum FPS",
        "MAX FPS" => "Maximum FPS",
        "1% LOW" => "1% low",
        "0.1% LOW" => "0.1% low",
        "FRAME TIME" => "Frame time",
        "FRAME GRAPH" => "Frame graph",
        "CPU" => "CPU usage",
        "CPU TEMP" => "CPU temperature",
        "CPU CLOCK" => "CPU clock",
        "CPU POWER" => "CPU power",
        "GPU" => "GPU usage",
        "GPU TEMP" => "GPU temperature",
        "HOTSPOT" => "GPU hotspot",
        "GPU CLOCK" => "GPU clock",
        "GPU POWER" => "GPU power",
        "GPU FAN" => "GPU fan speed",
        "VRAM" => "VRAM usage",
        "RAM" => "RAM usage",
        "PING" => "Ping",
        "LOSS" => "Packet loss",
        "DOWN" => "Download",
        "UP" => "Upload",
        other => other,
    }
}

struct FrameApp {
    readings: monitoring::Shared,
    fps: fps::Shared,
    // Every module index exactly once, in overlay order.
    order: [usize; MODULE_COUNT],
    page: Page,
    overlay_enabled: bool,
    position: Position,

    enabled: [bool; MODULE_COUNT],
    opacity: f32,

    compact_overlay: bool,
}

impl Default for FrameApp {
    fn default() -> Self {
        Self {
            readings: Default::default(),
            fps: Default::default(),
            order: std::array::from_fn(|i| i),
            page: Page::Overview,
            overlay_enabled: false,
            position: Position::TopLeft,

            enabled: MODULES.map(|m| m.default_on),
            opacity: 0.75,

            compact_overlay: false,
        }
    }
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(card())
        .stroke(egui::Stroke::new(1.0, border()))
        .corner_radius(14.0)
        .inner_margin(20.0)
}

fn panel<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    card_frame()
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

fn metric_card(ui: &mut egui::Ui, name: &str, value: &str, detail: &str) {
    panel(ui, |ui| {
        ui.label(note(name));
        ui.label(heading(value, 36.0));
        ui.label(note(detail));
    });
}

fn nav_button(ui: &mut egui::Ui, current: &mut Page, page: Page, label: &str) {
    let selected = *current == page;
    let text = egui::RichText::new(label)
        .font(bold(14.0))
        .color(if selected { ink() } else { muted() });
    let button = egui::Button::new(text)
        .fill(if selected { tint() } else { sidebar() })
        .stroke(egui::Stroke::NONE)
        .corner_radius(9.0);
    let response = ui.add_sized([172.0, 40.0], button);
    if selected {
        let bar = egui::Rect::from_center_size(
            response.rect.left_center() + egui::vec2(2.0, 0.0),
            egui::vec2(3.0, 18.0),
        );
        ui.painter().rect_filled(bar, 2.0, accent());
    }
    if response.clicked() {
        *current = page;
    }
}

fn position_selector(ui: &mut egui::Ui, selected: &mut Position) {
    ui.label(heading("Screen position", 15.0));

    let tile_size = egui::vec2(128.0, 40.0);

    egui::Grid::new("frame_position_grid")
        .num_columns(3)
        .spacing(egui::vec2(8.0, 8.0))
        .show(ui, |ui| {
            // Top row
            position_tile(ui, selected, Position::TopLeft, tile_size);
            position_tile(ui, selected, Position::TopMiddle, tile_size);
            position_tile(ui, selected, Position::TopRight, tile_size);
            ui.end_row();

            // Middle row
            position_tile(ui, selected, Position::MiddleLeft, tile_size);

            // The centre reserves exactly one tile's space.
            // It has no text, outline, background or interaction.
            ui.allocate_space(tile_size);

            position_tile(ui, selected, Position::MiddleRight, tile_size);
            ui.end_row();

            // Bottom row
            position_tile(ui, selected, Position::BottomLeft, tile_size);
            position_tile(ui, selected, Position::BottomMiddle, tile_size);
            position_tile(ui, selected, Position::BottomRight, tile_size);
            ui.end_row();
        });
}

fn position_tile(
    ui: &mut egui::Ui,
    selected: &mut Position,
    position: Position,
    size: egui::Vec2,
) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());

    if response.clicked() {
        *selected = position;
    }

    let active = *selected == position;
    let hovered = response.hovered() || response.has_focus();

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, position.label())
    });

    let background = match (active, hovered) {
        (true, _) => tint(),
        (false, true) => control(),
        (false, false) => control(),
    };

    let outline = if active {
        egui::Stroke::new(1.5, accent())
    } else if hovered {
        egui::Stroke::new(1.0, accent().gamma_multiply(0.5))
    } else {
        egui::Stroke::new(1.0, border())
    };

    let text = if active {
        accent()
    } else if hovered {
        ink()
    } else {
        muted()
    };

    ui.painter()
        .rect(rect, 8.0, background, outline, egui::StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        position.label(),
        egui::FontId::proportional(12.0),
        text,
    );
}

impl FrameApp {
    fn module_count(&self) -> usize {
        self.enabled.iter().filter(|&&on| on).count()
    }

    /// Measures the enabled modules. Returns None when there are none.
    fn overlay_layout(&self, painter: &egui::Painter) -> Option<OverlayLayout> {
        let compact = self.compact_overlay;
        let padding = if compact { 7.0 } else { 12.0 };
        let gap = if compact { 10.0 } else { 16.0 };
        let label_font = egui::FontId::proportional(if compact { 9.0 } else { 10.0 });
        let value_font = bold(if compact { 15.0 } else { 20.0 });

        let text = |s: &str, font: &egui::FontId, color| {
            painter.layout_no_wrap(s.to_owned(), font.clone(), color)
        };
        let value_height = text("0", &value_font, egui::Color32::WHITE).size().y;

        let on: Vec<usize> = self
            .order
            .iter()
            .copied()
            .filter(|&i| self.enabled[i])
            .collect();
        let readings = self.readings.lock().map(|r| *r).unwrap_or_default();
        let fps = self.fps.lock().map(|f| f.clone()).unwrap_or_default();

        let mut cells = Vec::new();
        let mut y = padding;
        let mut total_width: f32 = 0.0;

        for row in on.chunks(MODULES_PER_ROW) {
            let mut x = padding;
            let mut row_height: f32 = 0.0;

            for &index in row {
                let module = &MODULES[index];
                let label = text(module.name, &label_font, egui::Color32::from_gray(190));
                let value = (!module.placeholder.is_empty())
                    .then(|| {
                        let shown = reading(module, &readings, &fps);
                        text(&shown, &value_font, egui::Color32::WHITE)
                    });
                let reading_width = if value.is_some() {
                    text(module.widest, &value_font, egui::Color32::WHITE).size().x
                } else {
                    GRAPH_WIDTH
                };
                let width = label.size().x.max(reading_width).ceil();

                row_height = row_height.max(label.size().y + value_height);
                cells.push(Cell {
                    module: index,
                    size: egui::vec2(width, label.size().y + value_height),
                    offset: egui::vec2(x + width / 2.0, y),
                    label,
                    value,
                    value_height,
                });
                x += width + gap;
            }

            total_width = total_width.max(x - gap + padding);
            y += row_height + padding;
        }

        (!cells.is_empty()).then(|| OverlayLayout {
            size: egui::vec2(total_width, y).ceil(),
            cells,
            opacity: self.opacity,
            graph: fps.graph,
        })
    }

    /// Lets the person drag one preview cell onto another to move it.
    fn drag_modules(&mut self, ui: &mut egui::Ui, layout: &OverlayLayout, origin: egui::Pos2) {
        let rects: Vec<(usize, egui::Rect)> = layout
            .cells
            .iter()
            .map(|cell| {
                let top_left = origin + cell.offset - egui::vec2(cell.size.x / 2.0, 0.0);
                (cell.module, egui::Rect::from_min_size(top_left, cell.size).expand(4.0))
            })
            .collect();

        for &(module, rect) in &rects {
            let id = ui.scope_id().with(("overlay_module", module));
            let response = ui
                .interact(rect, id, egui::Sense::drag())
                .on_hover_cursor(egui::CursorIcon::Grab);
            let outline = egui::Stroke::new(1.5, accent());

            if response.hovered() || response.dragged() {
                ui.painter()
                    .rect_stroke(rect, 5.0, outline, egui::StrokeKind::Inside);
            }

            let target = response.interact_pointer_pos().and_then(|pointer| {
                rects
                    .iter()
                    .find(|(other, r)| *other != module && r.contains(pointer))
            });
            let Some(&(other, other_rect)) = target else {
                continue;
            };

            if response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                ui.painter().rect_filled(other_rect, 5.0, accent().gamma_multiply(0.25));
            }

            if response.drag_stopped() {
                let mut order = self.order.to_vec();
                let from = order.iter().position(|&i| i == module);
                let to = order.iter().position(|&i| i == other);
                if let (Some(from), Some(to)) = (from, to) {
                    let moved = order.remove(from);
                    order.insert(to, moved);
                    self.order.copy_from_slice(&order);
                }
            }
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        let r = self.readings.lock().map(|r| *r).unwrap_or_default();
        let f = self.fps.lock().map(|f| f.clone()).unwrap_or_default();
        let show = |v: Option<f32>, unit: &str| {
            v.map_or_else(|| "--".to_owned(), |v| format!("{v:.0}{unit}"))
        };
        let memory = match (r.ram_used_gb, r.ram_total_gb) {
            (Some(used), Some(total)) => format!("{used:.1} of {total:.1} GB"),
            _ => "Waiting for data".to_owned(),
        };
        let cards = [
            ("Frames per second", show(f.current, ""),
                format!("Average {}, 1% low {}", show(f.average, ""), show(f.low_1, ""))),
            ("Processor", show(r.cpu_percent, "%"),
                format!("{}, {}", show(r.cpu_temp_c, "°C"), show(r.cpu_power_w, " W"))),
            ("Graphics card", show(r.gpu_percent, "%"),
                format!("{}, {}", show(r.gpu_temp_c, "°C"), show(r.gpu_power_w, " W"))),
            ("Memory", show(r.ram_percent, "%"), memory),
        ];
        for row in cards.chunks(2) {
            ui.columns(2, |columns| {
                for (column, (name, value, detail)) in columns.iter_mut().zip(row) {
                    metric_card(column, name, value, detail);
                }
            });
        }
        panel(ui, |ui| {
            ui.label(heading("Current session", 15.0));
            ui.label(note(f.status.as_str()));
        });
    }

    fn overlay_settings(&mut self, ui: &mut egui::Ui) {
        // Preview sits first so changes are visible without scrolling.
        panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    heading("Live preview", 15.0),
                );
            });

            ui.add_space(12.0);

            if let Some(layout) = self.overlay_layout(ui.painter()) {
                let (rect, _) = ui.allocate_exact_size(layout.size, egui::Sense::hover());
                layout.paint(ui.painter(), rect.min);
                self.drag_modules(ui, &layout, rect.min);
            } else {
                ui.label(
                    egui::RichText::new("Enable at least one module to see the preview.")
                        .size(12.0)
                        .color(muted()),
                );
            }

            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(
                    "Drag a reading to move it. Readings showing -- have no data.",
                )
                .size(11.0)
                .color(muted()),
            );
        });

        ui.add_space(15.0);

        panel(ui, |ui| {
            position_selector(ui, &mut self.position);

            ui.add_space(10.0);

            ui.label(
                egui::RichText::new(format!(
                    "Selected position: {}",
                    self.position.label()
                ))
                .size(12.0)
                .color(accent()),
            );
        });

        ui.add_space(15.0);

        panel(ui, |ui| {
            ui.label(
                heading("Readings", 15.0),
            );

            ui.add_space(8.0);

            ui.horizontal(|ui| {
                if ui.button("Select all").clicked() {
                    self.enabled = [true; MODULE_COUNT];
                }
                if ui.button("Clear all").clicked() {
                    self.enabled = [false; MODULE_COUNT];
                }
                if ui.button("Reset order").clicked() {
                    self.order = std::array::from_fn(|i| i);
                }
                if ui.button("Reset to default").clicked() {
                    self.enabled = MODULES.map(|m| m.default_on); self.order = std::array::from_fn(|i| i); self.position = Position::TopLeft; self.opacity = 0.75; self.compact_overlay = false;
                }
            });

            let mut group = "";
            for (i, module) in MODULES.iter().enumerate() {
                if module.group == group {
                    continue;
                }
                group = module.group;

                ui.add_space(6.0);
                ui.label(note(match group { "MEMORY" => "Memory", "NETWORK" => "Network", g => g }));
                ui.horizontal_wrapped(|ui| {
                    for (other, on) in MODULES.iter().zip(self.enabled.iter_mut()).skip(i) {
                        if other.group == module.group {
                            let (fill, edge, color) = if *on {
                                (tint(), accent(), ink())
                            } else {
                                (control(), border(), muted())
                            };
                            let text = egui::RichText::new(picker_name(other.name))
                                .size(13.0)
                                .color(color);
                            let button = egui::Button::new(text)
                                .fill(fill)
                                .stroke(egui::Stroke::new(1.0, edge))
                                .corner_radius(8.0)
                                .min_size(egui::vec2(132.0, 34.0));

                            if ui.add(button).clicked() {
                                *on = !*on;
                            }
                        }
                    }
                });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(10.0);

            ui.checkbox(
                &mut self.compact_overlay,
                "Compact overlay layout",
            );

            ui.add_space(6.0);
            ui.add(
                egui::Slider::new(&mut self.opacity, 0.1..=1.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                    .custom_parser(|t| t.trim_end_matches('%').parse::<f64>().ok().map(|v| v / 100.0))
                    .text("Background opacity"),
            );
            ui.add_space(6.0);

            let count = self.module_count();

            ui.label(
                egui::RichText::new(format!(
                    "{} module{} enabled",
                    count,
                    if count == 1 { "" } else { "s" }
                ))
                .size(11.0)
                .color(muted()),
            );
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        panel(ui, |ui| {
            ui.label(heading("Appearance", 15.0));
            ui.label(note("Theme"));
            ui.horizontal(|ui| {
                for (i, name) in THEMES.iter().enumerate() {
                    let on = THEME.load(Relaxed) == i;
                    let button = egui::Button::new(*name)
                        .fill(if on { tint() } else { control() })
                        .stroke(egui::Stroke::new(1.5, if on { accent() } else { border() }))
                        .min_size(egui::vec2(120.0, 38.0));
                    if ui.add(button).clicked() {
                        THEME.store(i, Relaxed);
                    }
                }
            });
            ui.label(note("Accent colour"));
            ui.horizontal(|ui| {
                for (i, name) in ACCENTS.iter().enumerate() {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
                    let light = THEME.load(Relaxed) == 2;
                    ui.painter().circle_filled(rect.center(), 11.0, shade(i, light));
                    if ACCENT.load(Relaxed) == i {
                        ui.painter()
                            .circle_stroke(rect.center(), 15.0, egui::Stroke::new(2.0, ink()));
                    }
                    if response.on_hover_text(*name).clicked() {
                        ACCENT.store(i, Relaxed);
                    }
                }
            });
        });

        panel(ui, |ui| {
            ui.label(heading("Controls", 15.0));
            hotkey::picker(ui);
            ui.label(note("Closing FRAME keeps it in the tray."));
        });

        panel(ui, |ui| {
            ui.label(heading("About", 15.0));
            ui.label(note(concat!("FRAME version ", env!("CARGO_PKG_VERSION"))));
            ui.label(note("Everything you need. Nothing you don't."));
        });
    }

    fn draw_overlay(&mut self, ctx: &egui::Context) {
        if !self.overlay_enabled {
            return;
        }

        // No enabled modules means no overlay window.
        let painter = ctx.layer_painter(egui::LayerId::background());
        let Some(size) = self.overlay_layout(&painter).map(|layout| layout.size) else {
            return;
        };

        let area = work_area(ctx.pixels_per_point()).unwrap_or_else(|| {
            let monitor = ctx
                .input(|i| i.viewport().monitor_size)
                .unwrap_or(egui::vec2(1920.0, 1080.0));
            egui::Rect::from_min_size(egui::Pos2::ZERO, monitor)
        });

        let mut close_requested = false;

        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("frame_overlay"),
            egui::ViewportBuilder::default()
                .with_title("FRAME Overlay")
                .with_inner_size(size)
                .with_position(self.position.coordinates(area, size))
                .with_decorations(false)
                .with_transparent(true)
                .with_always_on_top()
                .with_mouse_passthrough(true)
                .with_resizable(false)
                .with_taskbar(false)
                .with_active(false),
            |ui, _class| {
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    close_requested = true;
                }

                if let Some(layout) = self.overlay_layout(ui.painter()) {
                    layout.paint(ui.painter(), ui.max_rect().min);
                }
            },
        );

        if close_requested {
            self.overlay_enabled = false;
        }
    }
}

impl eframe::App for FrameApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        settings::sync(self);
        tray::update(&ctx, &mut self.overlay_enabled);

        apply_style(&ctx);
        *ui.style_mut() = (*ctx.global_style()).clone();

        // The main window is created transparent (the overlay needs that),
        // so it must paint its own solid background.
        ui.painter().rect_filled(ctx.viewport_rect(), 0.0, bg());

        let available_height = ui.available_height();

        ui.horizontal(|ui| {
            // Sidebar
            ui.allocate_ui_with_layout(
                egui::vec2(205.0, available_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(sidebar())
                        .inner_margin(egui::Margin {
                            left: 15,
                            right: 15,
                            top: 15,
                            bottom: 15,
                        })
                        .show(ui, |ui| {
                            ui.set_min_height(available_height - 30.0);

                            ui.label(egui::RichText::new("FRAME").font(bold(24.0)).color(accent()));
                            ui.add_space(18.0);

                            nav_button(ui, &mut self.page, Page::Overview, "Overview");
                            nav_button(ui, &mut self.page, Page::Overlay, "Overlay");
                            nav_button(ui, &mut self.page, Page::Settings, "Settings");

                        });
                },
            );

            // Main content
            let content_width = (ui.available_width() - 15.0).max(300.0);

            ui.allocate_ui_with_layout(
                egui::vec2(content_width, available_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.add_space(16.0);

                    ui.horizontal(|ui| {
                        let page_name = match self.page {
                            Page::Overview => "Overview",
                            Page::Overlay => "Overlay",
                            Page::Settings => "Settings",
                        };

                        ui.label(
                            egui::RichText::new(page_name)
                                .font(bold(22.0))
                                .color(ink()),
                        );

                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let on = self.overlay_enabled;
                                let (text, text_color, fill) = if on {
                                    ("Turn overlay off", accent(), card())
                                } else {
                                    ("Turn overlay on", bg(), accent())
                                };
                                let button = egui::Button::new(
                                    egui::RichText::new(text).size(14.0).strong().color(text_color),
                                )
                                .fill(fill)
                                .stroke(egui::Stroke::new(1.5, accent()))
                                .corner_radius(8.0)
                                .min_size(egui::vec2(170.0, 36.0));

                                if ui.add(button).clicked() {
                                    self.overlay_enabled = !on;
                                }
                            },
                        );
                    });

                    ui.add_space(18.0);

                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            match self.page {
                                Page::Overview => self.overview(ui),
                                Page::Overlay => self.overlay_settings(ui),
                                Page::Settings => self.settings(ui),
                            }
                        });
                },
            );
        });

        self.draw_overlay(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tray::remove();
        fps::stop();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}

fn main() -> eframe::Result {
    launch::run();
    setup::run();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([900.0, 620.0])
            .with_transparent(true)
            .with_title("FRAME").with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../icon.png")).unwrap_or_default()),
        // Glow (OpenGL) is used because of the transparent overlay.
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "FRAME",
        options,
        Box::new(|cc| {
            load_fonts(&cc.egui_ctx);
            Ok(Box::new(FrameApp {
                readings: monitoring::start(cc.egui_ctx.clone()),
                fps: fps::start(cc.egui_ctx.clone()),
                ..Default::default()
            }))
        }),
    )
}