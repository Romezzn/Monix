//! Visual theme editor (`Monix.exe --edit [theme]`).
//!
//! The canvas is drawn by the same Direct2D renderer as the panels, with
//! live sensor values, so what you see is exactly what the screen shows.
//! With "Live" on, every change is saved and running panels reload it.

use crate::groups;
use crate::i18n::{self, tr, trf};
use crate::config::{self, parse_color, Config, Element, Page, PanelCfg, Theme, Threshold, Views};
use crate::monitors::{self, Monitor};
use crate::render::{self, Frame, Gfx, Renderer};
use crate::sensors::{self, Shared};
use eframe::egui::{self, Color32, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

const ACCENT: Color32 = Color32::from_rgb(0, 200, 255);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layer {
    Overlay,
    Page(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Properties,
    Sensors,
    Screens,
}

#[derive(Clone)]
enum DragKind {
    Move,
    /// Bounding-box handle: 0..8 clockwise from top-left. Lines: 0 = start, 1 = end.
    Resize(u8),
    Marquee,
    Pan,
}

struct Drag {
    kind: DragKind,
    start: Pos2, // theme units (screen units for Pan)
    orig: Vec<(usize, Element)>,
    bounds: [f32; 4],
    /// Bounding box of the whole selection when the drag started.
    sel_box: [f32; 4],
    /// Boxes of the other elements, for smart guides.
    targets: Vec<[f32; 4]>,
}

/// An alignment line shown while dragging (theme units).
struct Guide {
    vertical: bool,
    pos: f32,
    from: f32,
    to: f32,
}

/// A snap line along one axis: (position, start, end on the other axis).
type SnapLine = (f32, f32, f32);

/// Edges and centers of every target, plus the edges and center of the screen.
fn snap_lines(targets: &[[f32; 4]], w: f32, h: f32, x_axis: bool) -> Vec<SnapLine> {
    let mut v = Vec::new();
    for t in targets {
        let (a0, a1, o0, o1) = span(*t, x_axis);
        for p in [a0, (a0 + a1) / 2.0, a1] {
            v.push((p, o0, o1));
        }
    }
    let (len, other) = if x_axis { (w, h) } else { (h, w) };
    for p in [0.0, len / 2.0, len] {
        v.push((p, 0.0, other));
    }
    v
}

/// (start, end) along the axis and (start, end) across it.
fn span(b: [f32; 4], x_axis: bool) -> (f32, f32, f32, f32) {
    if x_axis { (b[0], b[0] + b[2], b[1], b[1] + b[3]) } else { (b[1], b[1] + b[3], b[0], b[0] + b[2]) }
}

/// Smallest offset that puts one of `cands` on a line, if within `thr`.
fn best_line(cands: &[f32], lines: &[SnapLine], thr: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for &c in cands {
        for l in lines {
            let d = l.0 - c;
            if d.abs() <= thr && best.map_or(true, |b: f32| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    best
}

/// Nearest neighbours before and after `b` along the axis that overlap it across.
fn neighbours(b: [f32; 4], targets: &[[f32; 4]], x_axis: bool) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
    let (a0, a1, o0, o1) = span(b, x_axis);
    let mid = (a0 + a1) / 2.0;
    let (mut before, mut after): (Option<[f32; 4]>, Option<[f32; 4]>) = (None, None);
    for t in targets {
        let (t0, t1, p0, p1) = span(*t, x_axis);
        if p0 >= o1 || p1 <= o0 || t1 - t0 <= 0.0 {
            continue;
        }
        if t1 <= mid && t1 <= a0 + 1.0 && before.map_or(true, |x| span(x, x_axis).1 < t1) {
            before = Some(*t);
        }
        if t0 >= mid && t0 >= a1 - 1.0 && after.map_or(true, |x| span(x, x_axis).0 > t0) {
            after = Some(*t);
        }
    }
    (before, after)
}

/// Offset that makes the spacing even: centered between the two neighbours,
/// or repeating the gap the neighbour already has to its own neighbour.
fn best_gap(b: [f32; 4], targets: &[[f32; 4]], x_axis: bool, thr: f32) -> Option<f32> {
    let (a0, a1, _, _) = span(b, x_axis);
    let size = a1 - a0;
    let (before, after) = neighbours(b, targets, x_axis);
    let mut cands = Vec::new();
    if let (Some(l), Some(r)) = (before, after) {
        let (l1, r0) = (span(l, x_axis).1, span(r, x_axis).0);
        if r0 - l1 >= size {
            cands.push((l1 + r0 - size) / 2.0);
        }
    }
    if let Some(l) = before {
        if let (Some(ll), _) = neighbours(l, targets, x_axis) {
            let g = span(l, x_axis).0 - span(ll, x_axis).1;
            if g >= 0.0 {
                cands.push(span(l, x_axis).1 + g);
            }
        }
    }
    if let Some(r) = after {
        if let (_, Some(rr)) = neighbours(r, targets, x_axis) {
            let g = span(rr, x_axis).0 - span(r, x_axis).1;
            if g >= 0.0 {
                cands.push(span(r, x_axis).0 - g - size);
            }
        }
    }
    cands.into_iter().map(|c| c - a0).filter(|d| d.abs() <= thr).min_by(|a, b| a.abs().total_cmp(&b.abs()))
}

fn closest(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if x.abs() <= y.abs() { x } else { y }),
        (x, y) => x.or(y),
    }
}

/// Guides for every edge or center of `b` that sits on a snap line.
fn guides_for(b: [f32; 4], lx: &[SnapLine], ly: &[SnapLine]) -> Vec<Guide> {
    let mut out = Vec::new();
    for (x_axis, lines) in [(true, lx), (false, ly)] {
        let (a0, a1, o0, o1) = span(b, x_axis);
        for c in [a0, (a0 + a1) / 2.0, a1] {
            for l in lines {
                if (l.0 - c).abs() < 0.5 {
                    out.push(Guide { vertical: x_axis, pos: l.0, from: l.1.min(o0), to: l.2.max(o1) });
                }
            }
        }
    }
    out
}

/// Gap markers (theme units) where the spacing around `b` is even.
fn gap_marks(b: [f32; 4], targets: &[[f32; 4]]) -> Vec<(Pos2, Pos2, f32)> {
    let mut out = Vec::new();
    for x_axis in [true, false] {
        let (a0, a1, o0, o1) = span(b, x_axis);
        let (before, after) = neighbours(b, targets, x_axis);
        let mark = |from: f32, to: f32, t: [f32; 4]| {
            let (_, _, p0, p1) = span(t, x_axis);
            let m = (o0.max(p0) + o1.min(p1)) / 2.0;
            if x_axis { (Pos2::new(from, m), Pos2::new(to, m), to - from) } else { (Pos2::new(m, from), Pos2::new(m, to), to - from) }
        };
        let gl = before.map(|l| a0 - span(l, x_axis).1);
        let gr = after.map(|r| span(r, x_axis).0 - a1);
        let mut even = false;
        if let (Some(x), Some(y)) = (gl, gr) {
            even = (x - y).abs() < 0.5 && x > 0.5;
        }
        if let Some(l) = before {
            let rep = neighbours(l, targets, x_axis).0.map(|ll| span(l, x_axis).0 - span(ll, x_axis).1);
            if even || rep.zip(gl).map_or(false, |(a, b)| (a - b).abs() < 0.5 && b > 0.5) {
                out.push(mark(span(l, x_axis).1, a0, l));
                if let (Some(ll), false) = (neighbours(l, targets, x_axis).0, even) {
                    out.push(mark(span(ll, x_axis).1, span(l, x_axis).0, ll));
                }
            }
        }
        if let Some(r) = after {
            let rep = neighbours(r, targets, x_axis).1.map(|rr| span(rr, x_axis).0 - span(r, x_axis).1);
            if even || rep.zip(gr).map_or(false, |(a, b)| (a - b).abs() < 0.5 && b > 0.5) {
                out.push(mark(a1, span(r, x_axis).0, r));
                if let (Some(rr), false) = (neighbours(r, targets, x_axis).1, even) {
                    out.push(mark(span(r, x_axis).1, span(rr, x_axis).0, rr));
                }
            }
        }
    }
    out
}

/// Rounds to tenths so theme.json stays tidy.
fn tidy(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

/// Payload when dragging a sensor from the browser onto the canvas.
struct SensorDrag(String);

/// Layers dragged inside the layer list.
struct LayerDrag {
    items: Vec<usize>,
    group: bool,
}

enum LayerAction {
    Step { i: usize, up: bool, group: bool },
    Drop { items: Vec<usize>, target: usize, group: bool },
    Into { items: Vec<usize>, name: String },
    Lock { name: String, on: bool },
}

/// Smallest box around several boxes.
fn union(b: impl Iterator<Item = [f32; 4]>) -> Option<[f32; 4]> {
    b.map(|b| [b[0], b[1], b[0] + b[2], b[1] + b[3]])
        .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
        .map(|a| [a[0], a[1], a[2] - a[0], a[3] - a[1]])
}

struct NewTheme {
    name: String,
    w: f32,
    h: f32,
    copy_from: Option<String>,
}

enum Pending {
    Switch(String),
    Close,
}

pub struct Editor {
    gfx: Gfx,
    r: Renderer,
    snap: Shared,
    root: PathBuf,
    themes: Vec<String>,
    theme_name: String,
    theme: Theme,
    saved: Theme,
    committed: Theme,
    theme_stamp: Option<SystemTime>,
    load_error: Option<String>,
    undo: Vec<Theme>,
    redo: Vec<Theme>,
    layer: Layer,
    preview_page: usize,
    sel: Vec<usize>,
    /// Elements of the row under the pointer in the layer list.
    hot: Vec<usize>,
    bounds: Vec<[f32; 4]>,
    /// Which elements the cards' current views show (parallel to `bounds`).
    vis: Vec<bool>,
    /// View being edited on each interactive card.
    views: Views,
    tex: Option<egui::TextureHandle>,
    rendered: Option<(Theme, u64, (u32, u32), usize)>,
    painted: Instant,
    zoom: f32,
    pan: Vec2,
    drag: Option<Drag>,
    grid: f32,
    show_grid: bool,
    /// Smart guides: snap to other elements and the screen while dragging.
    smart: bool,
    guides: Vec<Guide>,
    gaps: Vec<(Pos2, Pos2, f32)>,
    live: bool,
    fonts: Vec<String>,
    filter: String,
    tab: Tab,
    cfg: Config,
    cfg_saved: Config,
    cfg_stamp: Option<SystemTime>,
    /// monix.json exists but can't be read: never overwrite it.
    cfg_error: Option<String>,
    /// Panel that shows the theme being edited.
    screen: usize,
    monitors: Vec<Monitor>,
    clipboard: Vec<Element>,
    /// Group whose folder must open in the layer list.
    reveal: Option<String>,
    /// Group being renamed: where, current name and the text typed so far.
    rename: Option<(Layer, String, String)>,
    new_theme: Option<NewTheme>,
    pending: Option<Pending>,
    status: (String, Instant),
    last_check: Instant,
    #[cfg(test)]
    canvas_at: (Pos2, f32),
}

pub fn run(theme: Option<String>) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(eframe::icon_data::from_png_bytes(include_bytes!("monix.png")).unwrap_or_default())
            .with_title(tr("Monix Editor"))
            .with_inner_size([1440.0, 880.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native("Monix Editor", options, Box::new(move |cc| Ok(Box::new(Editor::new(cc, theme)))))
        .map_err(|e| e.to_string())
}

fn list_themes(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root.join("themes"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("theme.json").is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

fn to_c32(s: &str) -> Color32 {
    let c = parse_color(s).unwrap_or([1.0; 4]);
    Color32::from_rgba_unmultiplied((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, (c[3] * 255.0) as u8)
}

fn hex(c: [u8; 4]) -> String {
    if c[3] == 255 {
        format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
    }
}

fn elements_mut(t: &mut Theme, layer: Layer) -> &mut Vec<Element> {
    match layer {
        Layer::Overlay => &mut t.overlay,
        Layer::Page(i) => {
            if t.pages.is_empty() {
                &mut t.elements
            } else {
                let i = i.min(t.pages.len() - 1);
                &mut t.pages[i].elements
            }
        }
    }
}

fn elements(t: &Theme, layer: Layer) -> &Vec<Element> {
    match layer {
        Layer::Overlay => &t.overlay,
        Layer::Page(i) => {
            if t.pages.is_empty() {
                &t.elements
            } else {
                &t.pages[i.min(t.pages.len() - 1)].elements
            }
        }
    }
}

/// Single-page themes keep elements in `elements`; the editor works with
/// pages, so it moves them into a first page.
fn normalize(mut t: Theme) -> Theme {
    if t.pages.is_empty() {
        t.pages.push(Page { name: trf("Page {}", &[&1]), elements: std::mem::take(&mut t.elements), ..Default::default() });
    }
    groups::gather(&mut t.overlay, &mut []);
    for p in &mut t.pages {
        groups::gather(&mut p.elements, &mut []);
    }
    t
}

/// ⏶ ⏷ at the right end of a layer row.
fn step_buttons(ui: &mut egui::Ui, down: bool, up: bool, i: usize, group: bool, action: &mut Option<LayerAction>) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if down && ui.small_button("⏷").on_hover_text(tr("Send backward")).clicked() {
            *action = Some(LayerAction::Step { i, up: false, group });
        }
        if up && ui.small_button("⏶").on_hover_text(tr("Bring forward")).clicked() {
            *action = Some(LayerAction::Step { i, up: true, group });
        }
    });
}

impl Editor {
    fn new(cc: &eframe::CreationContext, theme: Option<String>) -> Self {
        Self::create(&cc.egui_ctx, config::root_dir(), theme)
    }

    fn create(egui_ctx: &egui::Context, root: PathBuf, theme: Option<String>) -> Self {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        egui_ctx.set_visuals(egui::Visuals::dark());
        install_fonts(egui_ctx);
        let ctx = egui_ctx.clone();
        let snap = sensors::start(Arc::new(AtomicU64::new(1000)), move || ctx.request_repaint());
        let gfx = Gfx::new().expect("Direct2D");
        let fonts = render::system_fonts(&gfx);
        let themes = list_themes(&root);
        let cfg_path = root.join("monix.json");
        let cfg_stamp = config::mtime(&cfg_path);
        let (cfg, cfg_error) = match config::load_json::<Config>(&cfg_path) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), cfg_path.exists().then_some(e)),
        };
        let name = theme
            .filter(|t| themes.contains(t))
            .or_else(|| cfg.panels.first().map(|p| p.theme.clone()).filter(|t| themes.contains(t)))
            .or_else(|| themes.first().cloned())
            .unwrap_or_else(|| "default".into());
        let mut ed = Editor {
            r: Renderer::new(false),
            gfx,
            snap,
            themes,
            theme_name: String::new(),
            theme: Theme::default(),
            saved: Theme::default(),
            committed: Theme::default(),
            theme_stamp: None,
            load_error: None,
            undo: Vec::new(),
            redo: Vec::new(),
            layer: Layer::Page(0),
            preview_page: 0,
            sel: Vec::new(),
            bounds: Vec::new(),
            vis: Vec::new(),
            views: Views::new(),
            tex: None,
            rendered: None,
            painted: Instant::now(),
            zoom: 1.0,
            pan: Vec2::ZERO,
            drag: None,
            hot: Vec::new(),
            grid: 4.0,
            show_grid: false,
            smart: true,
            guides: Vec::new(),
            gaps: Vec::new(),
            live: true,
            fonts,
            filter: String::new(),
            tab: Tab::Properties,
            screen: cfg.panels.iter().position(|p| p.theme == name).unwrap_or(0),
            cfg_saved: cfg.clone(),
            cfg_stamp,
            cfg_error,
            cfg,
            monitors: monitors::list(),
            clipboard: Vec::new(),
            reveal: None,
            rename: None,
            new_theme: None,
            pending: None,
            status: (String::new(), Instant::now()),
            last_check: Instant::now(),
            #[cfg(test)]
            canvas_at: (Pos2::ZERO, 1.0),
            root,
        };
        ed.open_theme(&name);
        ed
    }

    fn theme_dir(&self) -> PathBuf {
        self.root.join("themes").join(&self.theme_name)
    }

    fn say(&mut self, s: impl Into<String>) {
        self.status = (s.into(), Instant::now());
    }

    fn dirty(&self) -> bool {
        self.theme != self.saved
    }

    fn open_theme(&mut self, name: &str) {
        self.theme_name = name.to_string();
        let path = self.theme_dir().join("theme.json");
        match config::load_json::<Theme>(&path) {
            Ok(t) => {
                let t = normalize(t);
                self.theme = t.clone();
                self.saved = t.clone();
                self.committed = t;
                self.load_error = None;
            }
            Err(e) => {
                self.load_error = Some(e);
                self.theme = normalize(Theme::default());
                self.saved = self.theme.clone();
                self.committed = self.theme.clone();
            }
        }
        self.theme_stamp = config::mtime(&path);
        self.undo.clear();
        self.redo.clear();
        self.sel.clear();
        self.rename = None;
        self.views.clear();
        self.layer = Layer::Page(0);
        self.preview_page = 0;
        self.rendered = None;
        let dir = self.theme_dir();
        self.r.set_theme_dir(&self.gfx, &dir);
    }

    /// True when the theme being edited is the one on its screen.
    fn on_screen(&self) -> bool {
        self.cfg.panels.get(self.screen).is_none_or(|p| p.theme == self.theme_name)
    }

    /// Puts the theme being edited on its screen (`commit` or `apply` write it).
    fn show_on_screen(&mut self) {
        if self.load_error.is_none() {
            if let Some(p) = self.cfg.panels.get_mut(self.screen) {
                p.theme = self.theme_name.clone();
            }
        }
    }

    /// Something in the editor is not on the screens yet.
    fn unapplied(&self) -> bool {
        self.dirty() || self.cfg != self.cfg_saved || !self.on_screen()
    }

    /// Sends everything to the screens: the design, its theme and the setup.
    fn apply(&mut self) {
        if self.dirty() {
            self.save();
            if self.dirty() {
                return; // `save` has said why
            }
        }
        self.show_on_screen();
        if self.cfg != self.cfg_saved && !self.save_config() {
            return;
        }
        self.say(tr("Changes applied"));
    }

    /// Changes which panel is being edited, opening the theme it shows.
    fn pick_screen(&mut self, i: usize) {
        if let Some(p) = self.cfg.panels.get(i) {
            let theme = p.theme.clone();
            if self.dirty() && !self.live {
                self.say(tr("Apply the changes first."));
                return;
            }
            self.screen = i;
            self.request_switch(theme);
        }
    }

    fn save(&mut self) {
        if self.load_error.is_some() {
            self.say(tr("Not saved: the theme file has an error. Fix it in a text editor first."));
            return;
        }
        let path = self.theme_dir().join("theme.json");
        match std::fs::write(&path, config::theme_to_json(&self.theme)) {
            Ok(_) => {
                self.saved = self.theme.clone();
                self.theme_stamp = config::mtime(&path);
                if !self.live {
                    self.say(trf("Saved {}", &[&path.display()]));
                }
            }
            Err(e) => {
                self.live = false; // don't retry on every frame
                self.say(trf("Save failed: {}", &[&e]));
            }
        }
    }

    fn save_config(&mut self) -> bool {
        let path = self.root.join("monix.json");
        let res = match &self.cfg_error {
            Some(e) => Err(e.clone()),
            None => std::fs::write(&path, serde_json::to_string_pretty(&self.cfg).unwrap()).map_err(|e| e.to_string()),
        };
        match res {
            Ok(_) => {
                self.cfg_saved = self.cfg.clone();
                self.cfg_stamp = config::mtime(&path);
                true
            }
            Err(e) => {
                self.live = false; // don't retry on every frame
                self.say(trf("Could not save monix.json: {}", &[&e]));
                false
            }
        }
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(self.theme.clone());
            self.theme = prev.clone();
            self.committed = prev;
            self.fix_selection();
            if self.live {
                self.save();
            }
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.theme.clone());
            self.theme = next.clone();
            self.committed = next;
            self.fix_selection();
            if self.live {
                self.save();
            }
        }
    }

    fn fix_selection(&mut self) {
        let n = elements(&self.theme, self.layer).len();
        self.sel.retain(|&i| i < n);
        if let Layer::Page(p) = self.layer {
            if p >= self.theme.pages.len() {
                self.layer = Layer::Page(self.theme.pages.len().saturating_sub(1));
            }
        }
    }

    /// Records an undo step once an edit gesture is over.
    fn commit(&mut self, ctx: &egui::Context) {
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input();
        if !busy && self.theme != self.committed {
            self.undo.push(std::mem::replace(&mut self.committed, self.theme.clone()));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
            if self.live {
                self.save();
            }
        }
        if !busy && self.live && self.cfg != self.cfg_saved && self.save_config() {
            self.say(tr("Changes applied"));
        }
    }

    fn snap(&self, v: f32) -> f32 {
        if self.grid >= 1.0 {
            (v / self.grid).round() * self.grid
        } else {
            v.round()
        }
    }

    fn add_element(&mut self, kind: &str, at: Pos2) {
        let mut e = Element { kind: kind.into(), ..Default::default() };
        let sensor = "cpu.load".to_string();
        match kind {
            "text" => {
                e.text = "{cpu.load}".into();
                e.size = 32.0;
            }
            "bar" => {
                (e.w, e.h, e.radius) = (300.0, 16.0, 8.0);
                e.sensor = sensor;
            }
            "graph" => {
                (e.w, e.h, e.thickness) = (300.0, 100.0, 2.0);
                e.sensor = sensor;
                e.fill = Some("#00C8FF30".into());
            }
            "gauge" => {
                (e.w, e.h, e.thickness) = (180.0, 180.0, 14.0);
                e.sensor = sensor;
            }
            "glass" => {
                (e.w, e.h, e.radius) = (260.0, 160.0, 28.0);
                if self.theme.backdrop.is_empty() {
                    self.theme.backdrop = "wallpaper".into();
                }
            }
            "liquid" => {
                (e.w, e.h, e.radius) = (140.0, 140.0, 70.0);
                e.direction = "up".into();
                e.sensor = sensor;
                e.gradient = vec!["#0A3BFF".into(), "#3CE0FF".into()];
            }
            "rect" => {
                (e.w, e.h, e.radius) = (200.0, 120.0, 12.0);
                e.color = Some("#1A2330".into());
            }
            "ellipse" => {
                (e.w, e.h) = (80.0, 80.0);
                e.color = Some("#00C8FF".into());
            }
            "line" => {
                (e.w, e.h, e.thickness) = (200.0, 0.0, 2.0);
                e.color = Some("#FFFFFF40".into());
            }
            "pages" => {
                e.x = 0.0;
                e.w = self.theme.width;
                e.h = 8.0;
                e.y = self.theme.height - 24.0;
            }
            "image" => {
                let Some(file) = self.pick_image() else { return };
                e.image = file;
                (e.w, e.h) = (128.0, 128.0);
            }
            _ => {}
        }
        if kind != "pages" {
            e.x = self.snap(at.x - if kind == "text" { 0.0 } else { e.w / 2.0 });
            e.y = self.snap(at.y - e.h / 2.0);
        }
        let list = elements_mut(&mut self.theme, self.layer);
        list.push(e);
        self.sel = vec![list.len() - 1];
        self.tab = Tab::Properties;
    }

    /// Opens a file dialog and copies the image into the theme folder.
    fn pick_image(&mut self) -> Option<String> {
        let src = open_file_dialog(&format!("{}\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0{}\0*.*\0\0", tr("Images"), tr("All files")))?;
        let src = PathBuf::from(src);
        let dir = self.theme_dir();
        let name = src.file_name()?.to_string_lossy().to_string();
        if src.parent() != Some(dir.as_path()) {
            if let Err(e) = std::fs::copy(&src, dir.join(&name)) {
                self.say(trf("Could not copy the image: {}", &[&e]));
                return None;
            }
        }
        self.r.set_theme_dir(&self.gfx, &dir);
        Some(name)
    }

    fn create_theme(&mut self, nt: &NewTheme) -> Result<String, String> {
        let slug = sensors::slug(&nt.name);
        if slug.is_empty() {
            return Err(tr("Choose a name").into());
        }
        let dir = self.root.join("themes").join(&slug);
        if dir.exists() {
            return Err(trf("A theme called \"{}\" already exists", &[&slug]));
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        match &nt.copy_from {
            Some(src) => {
                let sdir = self.root.join("themes").join(src);
                for e in std::fs::read_dir(&sdir).map_err(|e| e.to_string())?.flatten() {
                    if e.path().is_file() {
                        let _ = std::fs::copy(e.path(), dir.join(e.file_name()));
                    }
                }
                if let Ok(mut t) = config::load_json::<Theme>(&dir.join("theme.json")) {
                    t.name = nt.name.clone();
                    let _ = std::fs::write(dir.join("theme.json"), config::theme_to_json(&t));
                }
            }
            None => {
                let t = Theme {
                    name: nt.name.clone(),
                    width: nt.w,
                    height: nt.h,
                    pages: vec![Page {
                        name: trf("Page {}", &[&1]),
                        elements: vec![Element { kind: "text".into(), x: 40.0, y: 40.0, text: tr("Hello {cpu.name}").into(), size: 32.0, ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                };
                std::fs::write(dir.join("theme.json"), config::theme_to_json(&t)).map_err(|e| e.to_string())?;
            }
        }
        Ok(slug)
    }

    fn request_switch(&mut self, name: String) {
        if name == self.theme_name {
            return;
        }
        if self.dirty() && !self.live {
            self.pending = Some(Pending::Switch(name));
        } else {
            if self.dirty() {
                self.save();
            }
            self.open_theme(&name);
            if self.live {
                self.show_on_screen();
            }
        }
    }

    /// Reloads the theme if another program changed theme.json.
    fn check_external(&mut self) {
        if self.last_check.elapsed().as_secs_f32() < 1.0 {
            return;
        }
        self.last_check = Instant::now();
        let path = self.root.join("monix.json");
        let stamp = config::mtime(&path);
        if stamp != self.cfg_stamp && self.cfg == self.cfg_saved {
            self.cfg_stamp = stamp;
            match config::load_json::<Config>(&path) {
                Ok(c) => {
                    i18n::set(&c.language);
                    self.cfg = c.clone();
                    self.cfg_saved = c;
                    self.cfg_error = None;
                    self.screen = self.screen.min(self.cfg.panels.len().saturating_sub(1));
                }
                Err(e) => self.cfg_error = path.exists().then_some(e),
            }
        }
        let path = self.theme_dir().join("theme.json");
        let stamp = config::mtime(&path);
        if stamp != self.theme_stamp && !self.dirty() {
            let name = self.theme_name.clone();
            let (layer, page) = (self.layer, self.preview_page);
            let views = std::mem::take(&mut self.views);
            self.open_theme(&name);
            self.views = views;
            self.layer = layer;
            self.preview_page = page;
            self.fix_selection();
            self.say(tr("theme.json changed on disk: reloaded"));
        }
    }
}

impl eframe::App for Editor {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl Editor {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.check_external();
        self.shortcuts(&ctx);
        self.hot.clear();

        if ctx.input(|i| i.viewport().close_requested()) && (self.dirty() || self.cfg != self.cfg_saved) && self.pending.is_none() {
            if self.live {
                self.save();
                if self.cfg != self.cfg_saved {
                    self.save_config();
                }
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending = Some(Pending::Close);
            }
        }

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("left").resizable(true).default_size(250.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.left_panel(ui));
        });
        egui::Panel::right("right").resizable(true).default_size(340.0).show(ui, |ui| self.right_panel(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.canvas(ui));

        self.dialogs(&ctx);
        self.commit(&ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(trf("Monix Editor - {}", &[&format!("{}{}", self.theme_name, if self.dirty() { " *" } else { "" })])));
    }
}

impl Editor {
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let cmd = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
        if cmd(Key::S) {
            self.apply();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)) || cmd(Key::Y) {
            self.redo();
        }
        if !typing && cmd(Key::Z) {
            self.undo();
        }
        if typing {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G)) {
            self.ungroup_selection();
        }
        if cmd(Key::G) {
            self.group_selection();
        }
        if cmd(Key::A) {
            self.sel = (0..elements(&self.theme, self.layer).len()).collect();
        }
        if cmd(Key::C) || cmd(Key::X) {
            let list = elements(&self.theme, self.layer);
            self.clipboard = self.sel.iter().filter_map(|&i| list.get(i).cloned()).collect();
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::X)) {
            self.delete_selection();
        }
        if cmd(Key::V) && !self.clipboard.is_empty() {
            let items = self.clipboard.clone();
            self.paste(items, 16.0);
        }
        if cmd(Key::D) {
            let list = elements(&self.theme, self.layer);
            let items: Vec<Element> = self.sel.iter().filter_map(|&i| list.get(i).cloned()).collect();
            self.paste(items, 16.0);
        }
        if ctx.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace)) {
            self.delete_selection();
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.sel.clear();
        }
        let step = if ctx.input(|i| i.modifiers.shift) { 10.0 } else { 1.0 };
        let mut d = Vec2::ZERO;
        ctx.input(|i| {
            if i.key_pressed(Key::ArrowLeft) {
                d.x -= step;
            }
            if i.key_pressed(Key::ArrowRight) {
                d.x += step;
            }
            if i.key_pressed(Key::ArrowUp) {
                d.y -= step;
            }
            if i.key_pressed(Key::ArrowDown) {
                d.y += step;
            }
        });
        if d != Vec2::ZERO {
            self.sel = groups::expand(elements(&self.theme, self.layer), &self.sel);
            self.nudge(d.x, d.y);
        }
        if ctx.input(|i| i.key_pressed(Key::PageDown)) {
            self.switch_page(1);
        }
        if ctx.input(|i| i.key_pressed(Key::PageUp)) {
            self.switch_page(-1);
        }
    }

    fn switch_page(&mut self, d: i32) {
        let n = self.theme.pages.len().max(1) as i32;
        let cur = match self.layer {
            Layer::Page(p) => p as i32,
            Layer::Overlay => self.preview_page as i32,
        };
        let p = (cur + d).rem_euclid(n) as usize;
        self.layer = Layer::Page(p);
        self.preview_page = p;
        self.sel.clear();
    }

    fn view_key(&self) -> usize {
        match self.layer {
            Layer::Overlay => config::OVERLAY,
            Layer::Page(p) => p,
        }
    }

    /// Open view of a card, always one that exists.
    fn view_of(&self, name: &str) -> u32 {
        let n = config::view_count(elements(&self.theme, self.layer), name).max(1);
        config::current_view(&self.views, self.view_key(), name).min(n)
    }

    fn show_view(&mut self, name: &str, view: u32) {
        let key = self.view_key();
        self.views.entry(key).or_default().insert(name.to_string(), view);
        self.rendered = None;
    }

    /// Boxes of the visible elements among these.
    fn visible_box(&self, idx: &[usize]) -> Option<[f32; 4]> {
        union(idx.iter().filter(|&&i| self.vis.get(i) == Some(&true)).filter_map(|&i| self.bounds.get(i).copied()))
    }

    /// View tabs of a card: switch, add and delete.
    fn view_tabs(&mut self, ui: &mut egui::Ui, name: &str) {
        let layer = self.layer;
        let n = config::view_count(elements(&self.theme, layer), name);
        let cur = self.view_of(name);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Views"));
            for v in 1..=n {
                if ui.selectable_label(v == cur, format!(" {v} ")).clicked() {
                    self.show_view(name, v);
                }
            }
            if ui.button(tr("+ View")).on_hover_text(tr("Add a view to this card, starting as a copy of the open one. On the panel, tapping the card shows the next view.")).clicked() {
                if let Some((v, new)) = groups::add_view(elements_mut(&mut self.theme, layer), name, cur) {
                    self.show_view(name, v);
                    self.sel = new;
                    self.reveal = Some(name.to_string());
                }
            }
            if n > 1 && ui.button(tr("Delete view")).clicked() {
                groups::remove_view(elements_mut(&mut self.theme, layer), name, cur);
                self.show_view(name, cur.saturating_sub(1).max(1));
                self.sel = groups::members(elements(&self.theme, layer), name);
            }
        });
        if n > 1 {
            ui.weak(tr("Interactive card: tapping it on the panel shows the next view."));
        }
    }

    /// Moves exactly the selected elements.
    fn nudge(&mut self, dx: f32, dy: f32) {
        let list = elements_mut(&mut self.theme, self.layer);
        for &i in &self.sel {
            if let Some(e) = list.get_mut(i) {
                e.x += dx;
                e.y += dy;
            }
        }
    }

    fn group_selection(&mut self) {
        let list = elements_mut(&mut self.theme, self.layer);
        let base = groups::title(list, &self.sel).unwrap_or_else(|| tr("Group").into());
        if let Some(name) = groups::create(list, &mut self.sel, &base) {
            self.say(trf("Group \"{}\" created", &[&name]));
            self.tab = Tab::Properties;
        }
    }

    fn ungroup_selection(&mut self) {
        let list = elements_mut(&mut self.theme, self.layer);
        for i in self.sel.clone() {
            if let Some(name) = list.get(i).map(|e| e.group.clone()) {
                groups::dissolve(list, &name);
            }
        }
    }

    fn group_by_cards(&mut self) {
        let area = self.theme.width * self.theme.height;
        let list = elements_mut(&mut self.theme, self.layer);
        let n = groups::by_cards(list, &mut self.sel, &self.bounds, area, tr("Group"));
        self.say(if n == 0 { tr("No ungrouped cards found: a card is a box with elements on top.").to_string() } else { trf("{} groups created", &[&n]) });
    }

    /// Moves the selection to the overlay, or from the overlay to the page.
    fn move_to_other_layer(&mut self) {
        let list = elements_mut(&mut self.theme, self.layer);
        let whole = groups::whole(list, &self.sel).is_some();
        let mut sel = self.sel.clone();
        sel.sort_unstable();
        let mut items: Vec<Element> = sel.iter().filter_map(|&i| list.get(i).cloned()).collect();
        if !whole {
            for e in &mut items {
                e.group.clear();
                e.locked = false;
            }
        }
        self.delete_selection();
        self.layer = if self.layer == Layer::Overlay { Layer::Page(self.preview_page) } else { Layer::Overlay };
        self.paste(items, 0.0);
    }

    fn paste(&mut self, mut items: Vec<Element>, offset: f32) {
        let list = elements_mut(&mut self.theme, self.layer);
        groups::adopt(list, &mut items);
        let start = list.len();
        for mut e in items {
            e.x += offset;
            e.y += offset;
            list.push(e);
        }
        self.sel = (start..list.len()).collect();
        groups::gather(list, &mut self.sel);
    }

    fn delete_selection(&mut self) {
        let mut sel = self.sel.clone();
        sel.sort_unstable_by(|a, b| b.cmp(a));
        let list = elements_mut(&mut self.theme, self.layer);
        for i in sel {
            if i < list.len() {
                list.remove(i);
            }
        }
        groups::gather(list, &mut []); // renumbers views left empty
        self.sel.clear();
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("MONIX").strong().color(ACCENT));
            ui.separator();
            ui.label(tr("Theme"));
            let mut chosen = None;
            egui::ComboBox::from_id_salt("theme").selected_text(&self.theme_name).width(160.0).show_ui(ui, |ui| {
                for t in &self.themes {
                    if ui.selectable_label(*t == self.theme_name, t).clicked() {
                        chosen = Some(t.clone());
                    }
                }
            });
            if let Some(t) = chosen {
                self.request_switch(t);
            }
            // With several panels, which one this theme goes to.
            if self.cfg.panels.len() > 1 {
                let mut to = self.screen;
                egui::ComboBox::from_id_salt("screen").selected_text(format!("Panel {}", self.screen + 1)).width(80.0).show_ui(ui, |ui| {
                    for (i, p) in self.cfg.panels.iter().enumerate() {
                        ui.selectable_value(&mut to, i, format!("Panel {}: {}", i + 1, p.theme));
                    }
                });
                if to != self.screen {
                    self.pick_screen(to);
                }
            }
            if ui.button(tr("New…")).clicked() {
                self.new_theme = Some(NewTheme { name: tr("My theme").into(), w: 1024.0, h: 600.0, copy_from: None });
            }
            if ui.button(tr("Duplicate…")).clicked() {
                self.new_theme = Some(NewTheme {
                    name: trf("{} copy", &[&self.theme_name]),
                    w: self.theme.width,
                    h: self.theme.height,
                    copy_from: Some(self.theme_name.clone()),
                });
            }
            if ui.button(tr("Folder")).on_hover_text(tr("Open the theme folder")).clicked() {
                open_path(&self.theme_dir());
            }
            ui.separator();
            ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                if ui.button(tr("↶ Undo")).on_hover_text("Ctrl+Z").clicked() {
                    self.undo();
                }
            });
            ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                if ui.button(tr("↷ Redo")).on_hover_text("Ctrl+Y").clicked() {
                    self.redo();
                }
            });
            if ui.checkbox(&mut self.live, tr("Live")).on_hover_text(tr("Your screens show every change at once, including the theme you choose")).changed() && self.live {
                self.apply();
            }
            self.apply_button(ui);
            ui.separator();
            ui.label(tr("Grid snap"));
            ui.add(egui::DragValue::new(&mut self.grid).range(0.0..=64.0).speed(0.2).suffix(" px"));
            ui.checkbox(&mut self.show_grid, tr("Grid"));
            ui.checkbox(&mut self.smart, tr("Smart guides")).on_hover_text(tr("Snap to the edges and centers of other elements and of the screen, and keep the spacing even. Hold Alt to move freely."));
            ui.separator();
            if ui.button(tr("Fit")).clicked() {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
            ui.add(egui::Slider::new(&mut self.zoom, 0.25..=6.0).logarithmic(true).show_value(false).text(tr("Zoom")));
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(tr("Add:"));
            let center = Pos2::new(self.theme.width / 2.0, self.theme.height / 2.0);
            for (kind, label, tip) in [
                ("text", tr("T  Text"), tr("Text with sensor values, e.g. CPU {cpu.load}")),
                ("bar", tr("▬  Bar"), tr("Progress bar")),
                ("graph", tr("📈 Graph"), tr("History graph")),
                ("gauge", tr("◔  Gauge"), tr("Arc gauge")),
                ("image", tr("🖼 Image"), tr("Picture from a file")),
                ("rect", tr("▭  Box"), tr("Rectangle / card")),
                ("ellipse", tr("◯  Circle"), tr("Ellipse")),
                ("glass", tr("▢  Glass"), tr("Liquid glass over your wallpaper")),
                ("liquid", tr("◒  Liquid"), tr("Vessel that fills up with a sensor")),
                ("line", tr("╱  Line"), tr("Line")),
                ("pages", tr("•••  Page dots"), tr("Page indicator")),
            ] {
                if ui.button(label).on_hover_text(tip).clicked() {
                    self.add_element(kind, center);
                }
            }
        });
        ui.add_space(4.0);
    }

    fn apply_button(&mut self, ui: &mut egui::Ui) {
        ui.add_enabled_ui(self.unapplied(), |ui| {
            if ui.button(tr("Apply changes")).on_hover_text("Ctrl+S").clicked() {
                self.apply();
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(e) = &self.load_error {
                ui.colored_label(Color32::from_rgb(255, 90, 90), trf("Theme error: {}", &[&e]));
            } else if self.status.1.elapsed().as_secs() < 6 && !self.status.0.is_empty() {
                ui.label(&self.status.0);
            } else {
                ui.weak(tr("Drag to move · handles resize · Shift+click multi-select · arrows nudge · Ctrl+D duplicate · Del delete · Ctrl+wheel zoom · middle-drag pan · Alt moves freely · double-click edits one element of a locked group · drop sensors from the Sensors tab"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("{} × {}", self.theme.width, self.theme.height));
            });
        });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        let pages_title = trf("Pages ({})", &[&self.theme.pages.len()]);
        egui::CollapsingHeader::new(egui::RichText::new(pages_title).heading()).id_salt("sec_pages").default_open(true).show(ui, |ui| {
        if ui.selectable_label(self.layer == Layer::Overlay, tr("★ Overlay (on every page)")).clicked() {
            self.layer = Layer::Overlay;
            self.sel.clear();
        }
        let n = self.theme.pages.len();
        let mut action: Option<(&str, usize)> = None;
        for i in 0..n {
            let name = if self.theme.pages[i].name.is_empty() { trf("Page {}", &[&(i + 1)]) } else { self.theme.pages[i].name.clone() };
            ui.horizontal(|ui| {
                if ui.selectable_label(self.layer == Layer::Page(i), format!("{}. {name}", i + 1)).clicked() {
                    self.layer = Layer::Page(i);
                    self.preview_page = i;
                    self.sel.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if n > 1 && ui.small_button("✕").on_hover_text(tr("Delete page")).clicked() {
                        action = Some(("del", i));
                    }
                    if i + 1 < n && ui.small_button("⏷").clicked() {
                        action = Some(("down", i));
                    }
                    if i > 0 && ui.small_button("⏶").clicked() {
                        action = Some(("up", i - 1));
                    }
                });
            });
        }
        if let Some((a, i)) = action {
            match a {
                "del" => {
                    self.theme.pages.remove(i);
                }
                _ => self.theme.pages.swap(i, i + 1),
            }
            self.layer = Layer::Page(i.min(self.theme.pages.len() - 1));
            self.preview_page = i.min(self.theme.pages.len() - 1);
            self.sel.clear();
        }
        ui.horizontal(|ui| {
            if ui.button(tr("+ Page")).clicked() {
                self.theme.pages.push(Page { name: trf("Page {}", &[&(n + 1)]), ..Default::default() });
                self.layer = Layer::Page(n);
                self.preview_page = n;
                self.sel.clear();
            }
            if let Layer::Page(p) = self.layer {
                if ui.button(tr("Duplicate page")).clicked() {
                    let mut copy = self.theme.pages[p].clone();
                    copy.name = trf("{} copy", &[&copy.name]);
                    self.theme.pages.insert(p + 1, copy);
                    self.layer = Layer::Page(p + 1);
                    self.preview_page = p + 1;
                }
            }
        });

        if let Layer::Page(p) = self.layer {
            if let Some(page) = self.theme.pages.get_mut(p) {
                ui.add_space(4.0);
                egui::Grid::new("page").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    ui.label(tr("Name"));
                    ui.text_edit_singleline(&mut page.name);
                    ui.end_row();
                    ui.label(tr("Seconds"));
                    let mut custom = page.duration.is_some();
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut custom, "").changed() {
                            page.duration = custom.then_some(10.0);
                        }
                        match &mut page.duration {
                            Some(d) => {
                                ui.add(egui::DragValue::new(d).range(1.0..=3600.0).speed(0.2));
                            }
                            None => {
                                ui.weak(tr("theme default"));
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Background"));
                    opt_color(ui, "page_bg", &mut page.background);
                    ui.end_row();
                });
            }
        }

        });

        ui.add_space(6.0);
        ui.separator();
        let layers_title = trf("Layers ({})", &[&elements(&self.theme, self.layer).len()]);
        egui::CollapsingHeader::new(egui::RichText::new(layers_title).heading()).id_salt("sec_layers").default_open(true).show(ui, |ui| self.layers(ui));

        ui.add_space(10.0);
        ui.separator();
        egui::CollapsingHeader::new(egui::RichText::new(tr("Theme settings")).heading()).default_open(false).show(ui, |ui| self.theme_settings(ui));
    }

    fn layers(&mut self, ui: &mut egui::Ui) {
        let layer = self.layer;
        let list = elements(&self.theme, layer).clone();
        if list.is_empty() {
            ui.weak(tr("Empty. Use the Add buttons above."));
            return;
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.sel.is_empty(), |ui| {
                if ui.button(tr("Group")).on_hover_text(tr("Put the selected elements in a folder (Ctrl+G)")).clicked() {
                    self.group_selection();
                }
            });
            ui.add_enabled_ui(self.sel.iter().any(|&i| list.get(i).is_some_and(|e| !e.group.is_empty())), |ui| {
                if ui.button(tr("Ungroup")).on_hover_text("Ctrl+Shift+G").clicked() {
                    self.ungroup_selection();
                }
            });
            if ui.button(tr("By cards")).on_hover_text(tr("Make a group from each card (a box) and everything on top of it")).clicked() {
                self.group_by_cards();
            }
        });
        ui.add_space(4.0);
        // The buttons above may have changed the list.
        let list = elements(&self.theme, layer).clone();
        let mut action: Option<LayerAction> = None;
        // Top-most first, like most design tools.
        for block in groups::blocks(&list).into_iter().rev() {
            let name = list[block[0]].group.clone();
            if name.is_empty() {
                self.layer_row(ui, &list, block[0], &mut action);
                continue;
            }
            let id = ui.make_persistent_id(("group", format!("{layer:?}"), &name));
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
            if self.reveal.as_ref() == Some(&name) {
                state.set_open(true);
                self.reveal = None;
            }
            let locked = list[block[0]].locked;
            let selected = block.iter().all(|i| self.sel.contains(i));
            let partly = !selected && block.iter().any(|i| self.sel.contains(i));
            let (_, header, _) = state
                .show_header(ui, |ui| {
                    let tip = if locked { tr("Locked: its elements move together. Click to unlock.") } else { tr("Unlocked: its elements move freely. Click to lock.") };
                    if ui.small_button(if locked { "🔒" } else { "🔓" }).on_hover_text(tip).clicked() {
                        action = Some(LayerAction::Lock { name: name.clone(), on: !locked });
                    }
                    let short: String = if name.chars().count() > 14 { name.chars().take(13).chain(['…']).collect() } else { name.clone() };
                    let mut text = egui::RichText::new(format!("📁 {short} ({})", block.len())).strong();
                    if partly {
                        text = text.color(ACCENT);
                    }
                    let mut r = ui.selectable_label(selected, text).interact(Sense::click_and_drag());
                    if short != name {
                        r = r.on_hover_text(&name);
                    }
                    if r.clicked() {
                        if ui.input(|i| i.modifiers.shift || i.modifiers.command) {
                            self.sel.retain(|i| !block.contains(i));
                            if !selected {
                                self.sel.extend(&block);
                            }
                        } else {
                            self.sel = block.clone();
                            self.tab = Tab::Properties;
                        }
                    }
                    r.dnd_set_drag_payload(LayerDrag { items: block.clone(), group: true });
                    if let Some(d) = r.dnd_hover_payload::<LayerDrag>() {
                        if d.group {
                            ui.painter().hline(r.rect.x_range(), r.rect.top(), Stroke::new(2.0, ACCENT));
                        } else {
                            ui.painter().rect_stroke(r.rect, 2.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
                        }
                    }
                    if let Some(d) = r.dnd_release_payload::<LayerDrag>() {
                        action = Some(if d.group {
                            LayerAction::Drop { items: d.items.clone(), target: block[0], group: true }
                        } else {
                            LayerAction::Into { items: d.items.clone(), name: name.clone() }
                        });
                    }
                    let top = *block.last().unwrap();
                    step_buttons(ui, block[0] > 0, top + 1 < list.len(), block[0], true, &mut action);
                })
                .body(|ui| {
                    for &i in block.iter().rev() {
                        self.layer_row(ui, &list, i, &mut action);
                    }
                });
            if header.response.contains_pointer() {
                self.hot = block;
            }
        }
        let into_view = match &action {
            Some(LayerAction::Into { name, .. }) => self.view_of(name),
            _ => 0,
        };
        let list = elements_mut(&mut self.theme, layer);
        match action {
            Some(LayerAction::Step { i, up, group }) => groups::step(list, &mut self.sel, i, up, group),
            Some(LayerAction::Drop { items, target, group }) => groups::drop_on(list, &mut self.sel, &items, target, group),
            Some(LayerAction::Into { items, name }) => {
                if items.iter().all(|&i| i < list.len()) {
                    groups::assign(list, &mut self.sel, &items, &name, into_view);
                }
            }
            Some(LayerAction::Lock { name, on }) => {
                for i in groups::members(list, &name) {
                    list[i].locked = on;
                }
            }
            None => {}
        }
    }

    fn layer_row(&mut self, ui: &mut egui::Ui, list: &[Element], i: usize, action: &mut Option<LayerAction>) {
        let e = &list[i];
        let icon = match e.kind.as_str() {
            "text" => "T",
            "bar" => "▬",
            "graph" => "📈",
            "gauge" => "◔",
            "image" => "🖼",
            "rect" => "▭",
            "glass" => "▢",
            "liquid" => "◒",
            "ellipse" => "◯",
            "line" => "╱",
            "pages" => "•••",
            _ => "?",
        };
        let mut label = if e.kind == "text" { e.text.clone() } else if !e.sensor.is_empty() { format!("{} {}", i18n::kind(&e.kind), e.sensor) } else { i18n::kind(&e.kind).to_string() };
        let max = if e.group.is_empty() { 30 } else { 25 };
        if label.chars().count() > max {
            label = label.chars().take(max - 1).collect::<String>() + "…";
        }
        let selected = self.sel.contains(&i);
        let row = ui.horizontal(|ui| {
            let mut text = egui::RichText::new(if e.view > 0 { format!("{}· {icon}  {label}", e.view) } else { format!("{icon}  {label}") });
            if e.view > 0 && e.view != self.view_of(&e.group) {
                text = text.weak();
            }
            let r = ui.selectable_label(selected, text).interact(Sense::click_and_drag());
            if r.clicked() {
                if ui.input(|i| i.modifiers.shift || i.modifiers.command) {
                    if selected {
                        self.sel.retain(|&s| s != i);
                    } else {
                        self.sel.push(i);
                    }
                } else {
                    self.sel = vec![i];
                    self.tab = Tab::Properties;
                    if e.view > 0 && !e.group.is_empty() {
                        self.show_view(&e.group, e.view);
                    }
                }
            }
            // Several selected layers travel together, except when the
            // selection is just this element's own group.
            let items = if selected && groups::whole(list, &self.sel).is_none() { self.sel.clone() } else { vec![i] };
            r.dnd_set_drag_payload(LayerDrag { items, group: false });
            if r.dnd_hover_payload::<LayerDrag>().is_some() {
                ui.painter().hline(r.rect.x_range(), r.rect.top(), Stroke::new(2.0, ACCENT));
            }
            if let Some(d) = r.dnd_release_payload::<LayerDrag>() {
                *action = Some(LayerAction::Drop { items: d.items.clone(), target: i, group: d.group });
            }
            let same = |j: usize| e.group.is_empty() || list[j].group == e.group;
            step_buttons(ui, i > 0 && same(i - 1), i + 1 < list.len() && same(i + 1), i, false, action);
        });
        if row.response.contains_pointer() {
            self.hot = vec![i];
        }
    }

    /// Applies the name typed for a group, if it changed.
    fn finish_rename(&mut self) {
        self.rendered = None;
        let Some((layer, old, text)) = self.rename.take() else { return };
        let text = text.trim();
        if text.is_empty() || text == old {
            return;
        }
        let list = elements_mut(&mut self.theme, layer);
        let new = groups::unique_name(list, text);
        for i in groups::members(list, &old) {
            list[i].group = new.clone();
        }
        let key = if let Layer::Page(p) = layer { p } else { config::OVERLAY };
        if let Some(cards) = self.views.get_mut(&key) {
            if let Some(v) = cards.remove(&old) {
                cards.insert(new.clone(), v);
            }
        }
        self.reveal = Some(new);
    }

    /// Properties of a whole group: name, lock and position.
    fn group_properties(&mut self, ui: &mut egui::Ui, name: String) {
        let layer = self.layer;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("Group").to_uppercase()).strong().color(ACCENT));
            ui.weak(trf("{} elements", &[&self.sel.len()]));
        });
        ui.add_space(4.0);
        if self.rename.is_none() {
            self.rename = Some((layer, name.clone(), name.clone()));
        }
        let mut locked = groups::group_locked(elements(&self.theme, layer), &name);
        let area = self.visible_box(&self.sel);
        let mut done = false;
        let mut delta = Vec2::ZERO;
        egui::Grid::new("group_props").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label(tr("Name"));
            if let Some((_, _, text)) = &mut self.rename {
                done = ui.text_edit_singleline(text).lost_focus();
            }
            ui.end_row();
            if let Some(b) = area {
                ui.label(tr("Position"));
                ui.horizontal(|ui| {
                    let (mut x, mut y) = (b[0], b[1]);
                    if ui.add(egui::DragValue::new(&mut x).prefix("x ").max_decimals(1)).changed() {
                        delta.x = x - b[0];
                    }
                    if ui.add(egui::DragValue::new(&mut y).prefix("y ").max_decimals(1)).changed() {
                        delta.y = y - b[1];
                    }
                });
                ui.end_row();
            }
        });
        if delta != Vec2::ZERO {
            self.nudge(delta.x, delta.y);
        }
        let list = elements_mut(&mut self.theme, layer);
        if ui.checkbox(&mut locked, tr("🔒 Lock the layout")).on_hover_text(tr("The elements of the group always move together and keep their places")).changed() {
            for &i in &self.sel {
                list[i].locked = locked;
            }
        }
        if locked {
            ui.weak(tr("Double-click an element on the canvas to edit only that one."));
        }
        if done {
            self.finish_rename();
            ui.add_space(8.0);
            return;
        }
        ui.add_space(4.0);
        self.view_tabs(ui, &name);
        ui.add_space(8.0);
    }

    fn theme_settings(&mut self, ui: &mut egui::Ui) {
        let fonts = self.fonts.clone();
        let mut pick_bg = false;
        let t = &mut self.theme;
        egui::Grid::new("theme").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label(tr("Name"));
            ui.text_edit_singleline(&mut t.name);
            ui.end_row();
            ui.label(tr("Author"));
            ui.text_edit_singleline(&mut t.author);
            ui.end_row();
            ui.label(tr("Size"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut t.width).range(16.0..=8192.0));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut t.height).range(16.0..=8192.0));
            });
            ui.end_row();
            ui.label("");
            egui::ComboBox::from_id_salt("preset").selected_text(tr("Common sizes…")).show_ui(ui, |ui| {
                for (w, h) in SIZES.iter().copied().chain(self.monitors.iter().map(|m| (m.w as f32, m.h as f32))) {
                    if ui.selectable_label(false, format!("{w} × {h}")).clicked() {
                        t.width = w;
                        t.height = h;
                    }
                }
            });
            ui.end_row();
            ui.label(tr("Background"));
            color_field(ui, "theme_bg", &mut t.background);
            ui.end_row();
            ui.label(tr("Image"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut t.background_image).desired_width(110.0));
                if ui.small_button("…").clicked() {
                    pick_bg = true;
                }
            });
            ui.end_row();
            ui.label(tr("Liquid glass"));
            let mut on = t.backdrop == "wallpaper";
            if ui.checkbox(&mut on, tr("Over your wallpaper")).changed() {
                t.backdrop = if on { "wallpaper".into() } else { String::new() };
            }
            ui.end_row();
            if t.is_glass() {
                ui.label(tr("Currents"));
                ui.add(egui::Slider::new(&mut t.flow, 0.0..=3.0));
                ui.end_row();
                ui.label(tr("Smoothness"));
                ui.add(egui::DragValue::new(&mut t.fps).range(5..=60).suffix(" fps"));
                ui.end_row();
                ui.label(tr("Numbers change every"));
                ui.add(egui::DragValue::new(&mut t.number_seconds).range(0.0..=30.0).speed(0.1).suffix(" s"));
                ui.end_row();
            }
            ui.label(tr("Font"));
            font_field(ui, "theme_font", &mut t.font, &fonts);
            ui.end_row();
            ui.label(tr("Text color"));
            color_field(ui, "theme_color", &mut t.color);
            ui.end_row();
            ui.label(tr("Page seconds"));
            ui.add(egui::DragValue::new(&mut t.page_duration).range(1.0..=3600.0).speed(0.2));
            ui.end_row();
            ui.label(tr("Transition"));
            combo(ui, "transition", &mut t.transition, &[("slide", tr("Slide")), ("fade", tr("Fade")), ("none", tr("None"))]);
            ui.end_row();
            ui.label(tr("Duration"));
            ui.add(egui::DragValue::new(&mut t.transition_ms).range(0..=3000).suffix(" ms"));
            ui.end_row();
        });
        if pick_bg {
            if let Some(f) = self.pick_image() {
                self.theme.background_image = f;
            }
        }
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Properties, tr("Properties"));
            ui.selectable_value(&mut self.tab, Tab::Sensors, tr("Sensors"));
            ui.selectable_value(&mut self.tab, Tab::Screens, tr("Screens"));
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
            Tab::Properties => self.properties(ui),
            Tab::Sensors => self.sensor_browser(ui),
            Tab::Screens => self.screens(ui),
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        let layer = self.layer;
        let whole = groups::whole(elements(&self.theme, layer), &self.sel);
        // Clicking elsewhere while typing a group's name keeps the new name.
        if self.rename.as_ref().is_some_and(|r| r.0 != layer || whole.as_ref() != Some(&r.1)) {
            self.finish_rename();
        }
        if self.sel.is_empty() {
            ui.weak(tr("Select an element on the canvas or in Layers.\n\nTip: drag a sensor from the Sensors tab onto the canvas to create a text, or onto an element to connect it."));
            return;
        }
        if self.sel.len() > 1 {
            // A locked group counts as one piece; aligning needs two or more.
            let mut can_align = true;
            match whole {
                Some(name) => {
                    can_align = !groups::group_locked(elements(&self.theme, layer), &name);
                    self.group_properties(ui, name);
                }
                None => {
                    ui.label(trf("{} elements selected", &[&self.sel.len()]));
                    ui.add_space(6.0);
                }
            }
            if can_align {
                ui.label(tr("Align"));
                ui.horizontal_wrapped(|ui| {
                    for (k, label) in [("l", tr("⇤ Left")), ("c", tr("↔ Center")), ("r", tr("⇥ Right")), ("t", tr("⤒ Top")), ("m", tr("↕ Middle")), ("b", tr("⤓ Bottom"))] {
                        if ui.button(label).clicked() {
                            self.align(k);
                        }
                    }
                });
                ui.add_space(6.0);
            }
            ui.horizontal_wrapped(|ui| {
                let list = elements(&self.theme, layer);
                let is_group = groups::whole(list, &self.sel).is_some();
                if !is_group && ui.button(tr("Group")).on_hover_text(tr("Put the selected elements in a folder (Ctrl+G)")).clicked() {
                    self.group_selection();
                }
                if is_group && ui.button(tr("Ungroup")).on_hover_text("Ctrl+Shift+G").clicked() {
                    self.ungroup_selection();
                }
                if ui.button(tr("Duplicate")).clicked() {
                    let list = elements(&self.theme, layer);
                    let items = self.sel.iter().filter_map(|&i| list.get(i).cloned()).collect();
                    self.paste(items, 16.0);
                }
                let to = if self.layer == Layer::Overlay { tr("Move to page") } else { tr("Move to overlay") };
                if ui.button(to).on_hover_text(tr("Overlay elements appear on every page")).clicked() {
                    self.move_to_other_layer();
                }
                if ui.button(tr("Delete selected")).clicked() {
                    self.delete_selection();
                }
            });
            return;
        }
        let idx = self.sel[0];
        let fonts = self.fonts.clone();
        let snap = self.snap.clone();
        let mut pick = false;
        let locked = groups::locked(elements(&self.theme, layer), idx);
        self.group_combo(ui, idx);
        // group_combo may have moved the element or selected a new view.
        if self.sel.len() != 1 {
            return;
        }
        let idx = self.sel[0];
        if locked {
            ui.weak(tr("In a locked group: unlock it (🔒 in Layers) to move or resize this element."));
        }
        ui.add_space(4.0);
        {
            let Some(e) = elements_mut(&mut self.theme, layer).get_mut(idx) else { return };
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(i18n::kind(&e.kind).to_uppercase()).strong().color(ACCENT));
                ui.weak(format!("#{idx}"));
            });
            ui.add_space(4.0);
            let k = e.kind.clone();
            egui::Grid::new("props").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label(tr("Position"));
                ui.add_enabled_ui(!locked, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut e.x).prefix("x "));
                        ui.add(egui::DragValue::new(&mut e.y).prefix("y "));
                    });
                });
                ui.end_row();
                ui.label(tr("Size"));
                ui.add_enabled_ui(!locked, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut e.w).prefix("w "));
                        ui.add(egui::DragValue::new(&mut e.h).prefix("h "));
                    });
                });
                ui.end_row();
                if k == "text" {
                    ui.label("");
                    ui.weak(if e.w <= 0.0 { tr("w = 0: auto width, x is the anchor") } else { tr("text wraps inside the box") });
                    ui.end_row();
                }

                if matches!(k.as_str(), "text" | "bar" | "graph" | "gauge" | "rect" | "ellipse" | "line" | "liquid") {
                    ui.label(tr("Sensor"));
                    sensor_field(ui, &mut e.sensor, &snap);
                    ui.end_row();
                }

                if k == "text" {
                    ui.label(tr("Text"));
                    ui.add(egui::TextEdit::multiline(&mut e.text).desired_rows(2).desired_width(f32::INFINITY));
                    ui.end_row();
                    ui.label("");
                    let snap_r = snap.read().unwrap();
                    ui.weak(format!("= {}", render::expand(&e.text, &snap_r)));
                    ui.end_row();
                    ui.label(tr("Font"));
                    let mut f = e.font.clone().unwrap_or_default();
                    if font_field(ui, "el_font", &mut f, &fonts) {
                        e.font = (!f.is_empty()).then_some(f);
                    }
                    ui.end_row();
                    ui.label(tr("Size"));
                    ui.add(egui::DragValue::new(&mut e.size).range(4.0..=600.0).speed(0.3));
                    ui.end_row();
                    ui.label(tr("Weight"));
                    let mut w = match &e.weight {
                        serde_json::Value::String(s) => s.clone(),
                        serde_json::Value::Number(n) => n.to_string(),
                        _ => "normal".into(),
                    };
                    if combo(ui, "weight", &mut w, &[("thin", tr("Thin")), ("light", tr("Light")), ("normal", tr("Normal")), ("medium", tr("Medium")), ("semibold", tr("Semibold")), ("bold", tr("Bold")), ("black", tr("Black"))]) {
                        e.weight = if w == "normal" { serde_json::Value::Null } else { serde_json::Value::String(w) };
                    }
                    ui.end_row();
                    ui.label(tr("Style"));
                    ui.checkbox(&mut e.italic, tr("Italic"));
                    ui.end_row();
                    ui.label(tr("Align"));
                    combo(ui, "align", &mut e.align, &[("left", tr("Left")), ("center", tr("Center")), ("right", tr("Right"))]);
                    ui.end_row();
                    if e.h > 0.0 {
                        ui.label(tr("Vertical"));
                        combo(ui, "valign", &mut e.valign, &[("top", tr("Top")), ("middle", tr("Middle")), ("bottom", tr("Bottom"))]);
                        ui.end_row();
                    }
                    ui.label(tr("Color"));
                    opt_color(ui, "color", &mut e.color);
                    ui.end_row();
                    ui.label(tr("Shadow"));
                    opt_color(ui, "shadow", &mut e.shadow);
                    ui.end_row();
                }

                if matches!(k.as_str(), "bar" | "graph" | "gauge" | "liquid") {
                    ui.label(tr("Min"));
                    opt_num(ui, &mut e.min);
                    ui.end_row();
                    ui.label(tr("Max"));
                    opt_num(ui, &mut e.max);
                    ui.end_row();
                }

                match k.as_str() {
                    "bar" => {
                        ui.label(tr("Direction"));
                        combo(ui, "dir", &mut e.direction, &[("right", tr("→ Right")), ("left", tr("← Left")), ("up", tr("↑ Up")), ("down", tr("↓ Down"))]);
                        ui.end_row();
                        ui.label(tr("Color"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Background"));
                        opt_color(ui, "bg", &mut e.background);
                        ui.end_row();
                        ui.label(tr("Radius"));
                        ui.add(egui::DragValue::new(&mut e.radius).range(0.0..=500.0));
                        ui.end_row();
                        ui.label(tr("Segments"));
                        ui.add(egui::DragValue::new(&mut e.segments).range(0..=200));
                        ui.end_row();
                        if e.segments > 0 {
                            ui.label(tr("Gap"));
                            ui.add(egui::DragValue::new(&mut e.gap).range(0.0..=50.0));
                            ui.end_row();
                        }
                        ui.label(tr("Border"));
                        opt_color(ui, "stroke", &mut e.stroke);
                        ui.end_row();
                    }
                    "graph" => {
                        ui.label(tr("Samples"));
                        ui.add(egui::DragValue::new(&mut e.samples).range(2..=600));
                        ui.end_row();
                        ui.label(tr("Line"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Thickness"));
                        ui.add(egui::DragValue::new(&mut e.thickness).range(0.5..=20.0).speed(0.1));
                        ui.end_row();
                        ui.label(tr("Fill"));
                        opt_color(ui, "fill", &mut e.fill);
                        ui.end_row();
                        ui.label(tr("Grid"));
                        opt_color(ui, "grid", &mut e.grid);
                        ui.end_row();
                        ui.label(tr("Background"));
                        opt_color(ui, "bg", &mut e.background);
                        ui.end_row();
                        ui.label(tr("Radius"));
                        ui.add(egui::DragValue::new(&mut e.radius).range(0.0..=500.0));
                        ui.end_row();
                    }
                    "gauge" => {
                        ui.label(tr("Start angle"));
                        ui.add(egui::DragValue::new(&mut e.start_angle).range(-360.0..=360.0).suffix("°"));
                        ui.end_row();
                        ui.label(tr("Sweep"));
                        ui.add(egui::DragValue::new(&mut e.sweep).range(-360.0..=360.0).suffix("°"));
                        ui.end_row();
                        ui.label(tr("Thickness"));
                        ui.add(egui::DragValue::new(&mut e.thickness).range(1.0..=200.0));
                        ui.end_row();
                        ui.label(tr("Color"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Background"));
                        opt_color(ui, "bg", &mut e.background);
                        ui.end_row();
                        ui.label(tr("Segments"));
                        ui.add(egui::DragValue::new(&mut e.segments).range(0..=200));
                        ui.end_row();
                        if e.segments > 0 {
                            ui.label(tr("Gap"));
                            ui.add(egui::DragValue::new(&mut e.gap).range(0.0..=50.0));
                            ui.end_row();
                        } else {
                            ui.label(tr("Flat ends"));
                            ui.checkbox(&mut e.flat, "");
                            ui.end_row();
                        }
                        ui.label(tr("Needle"));
                        opt_color(ui, "needle", &mut e.needle);
                        ui.end_row();
                        ui.label(tr("Needle image"));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut e.image).desired_width(120.0));
                            if ui.small_button("…").clicked() {
                                pick = true;
                            }
                        });
                        ui.end_row();
                    }
                    "image" => {
                        ui.label(tr("File"));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut e.image).desired_width(140.0));
                            if ui.small_button("…").clicked() {
                                pick = true;
                            }
                        });
                        ui.end_row();
                    }
                    "glass" => {
                        ui.label(tr("Tint"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Radius"));
                        ui.add(egui::DragValue::new(&mut e.radius).range(0.0..=500.0));
                        ui.end_row();
                        ui.label(tr("Blur"));
                        ui.add(egui::DragValue::new(&mut e.blur).range(0.0..=60.0).speed(0.2));
                        ui.end_row();
                        ui.label(tr("Refraction"));
                        ui.add(egui::Slider::new(&mut e.refraction, 0.0..=2.5));
                        ui.end_row();
                    }
                    "liquid" => {
                        ui.label(tr("Direction"));
                        combo(ui, "dir", &mut e.direction, &[("up", tr("↑ Up")), ("right", tr("→ Right"))]);
                        ui.end_row();
                        ui.label(tr("Color"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Radius"));
                        ui.add(egui::DragValue::new(&mut e.radius).range(0.0..=500.0));
                        ui.end_row();
                    }
                    "rect" | "ellipse" => {
                        ui.label(tr("Fill"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        if k == "rect" {
                            ui.label(tr("Radius"));
                            ui.add(egui::DragValue::new(&mut e.radius).range(0.0..=500.0));
                            ui.end_row();
                        }
                        ui.label(tr("Border"));
                        opt_color(ui, "stroke", &mut e.stroke);
                        ui.end_row();
                        if e.stroke.is_some() {
                            ui.label(tr("Border width"));
                            ui.add(egui::DragValue::new(&mut e.stroke_width).range(0.5..=50.0).speed(0.1));
                            ui.end_row();
                        }
                    }
                    "line" => {
                        ui.label(tr("Color"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Thickness"));
                        ui.add(egui::DragValue::new(&mut e.thickness).range(0.5..=100.0).speed(0.1));
                        ui.end_row();
                    }
                    "pages" => {
                        ui.label(tr("Current"));
                        opt_color(ui, "color", &mut e.color);
                        ui.end_row();
                        ui.label(tr("Others"));
                        opt_color(ui, "bg", &mut e.background);
                        ui.end_row();
                    }
                    _ => {}
                }
                ui.label(tr("Opacity"));
                ui.add(egui::Slider::new(&mut e.opacity, 0.0..=1.0));
                ui.end_row();
                if !e.sensor.is_empty() {
                    ui.label(tr("Moves with sensor")).on_hover_text(tr("Pixels it travels as the sensor goes from its minimum to its maximum"));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut e.move_x).prefix("X "));
                        ui.add(egui::DragValue::new(&mut e.move_y).prefix("Y "));
                    });
                    ui.end_row();
                }
            });

            if matches!(k.as_str(), "bar" | "liquid") {
                ui.add_space(8.0);
                ui.label(tr("Gradient (colors along the bar)"));
                list_colors(ui, &mut e.gradient);
            }
            if matches!(k.as_str(), "text" | "bar" | "gauge" | "rect" | "ellipse" | "line" | "liquid") {
                ui.add_space(8.0);
                ui.label(tr("Thresholds (color when the sensor ≥ value)"));
                thresholds(ui, &mut e.thresholds);
            }
        }
        if pick {
            if let Some(f) = self.pick_image() {
                if let Some(e) = elements_mut(&mut self.theme, layer).get_mut(idx) {
                    e.image = f;
                    if e.w <= 0.0 {
                        (e.w, e.h) = (128.0, 128.0);
                    }
                }
            }
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(tr("Duplicate")).clicked() {
                let e = elements(&self.theme, layer)[idx].clone();
                self.paste(vec![e], 16.0);
            }
            if ui.button(tr("Delete")).clicked() {
                self.delete_selection();
            }
            if self.theme.pages.len() > 1 || self.layer != Layer::Overlay {
                let to = if self.layer == Layer::Overlay { tr("Move to page") } else { tr("Move to overlay") };
                if ui.button(to).on_hover_text(tr("Overlay elements appear on every page")).clicked() {
                    self.move_to_other_layer();
                }
            }
        });
    }

    /// Which group a single element belongs to.
    fn group_combo(&mut self, ui: &mut egui::Ui, idx: usize) {
        let list = elements(&self.theme, self.layer);
        let Some(cur) = list.get(idx).map(|e| e.group.clone()) else { return };
        let names = groups::names(list);
        if names.is_empty() {
            return;
        }
        let mut chosen: Option<String> = None;
        ui.horizontal(|ui| {
            ui.label(tr("Group"));
            egui::ComboBox::from_id_salt("el_group").selected_text(if cur.is_empty() { tr("None") } else { cur.as_str() }).show_ui(ui, |ui| {
                if ui.selectable_label(cur.is_empty(), tr("None")).clicked() {
                    chosen = Some(String::new());
                }
                for n in &names {
                    if ui.selectable_label(cur == *n, n).clicked() {
                        chosen = Some(n.clone());
                    }
                }
            });
        });
        if let Some(n) = chosen.filter(|n| *n != cur) {
            let view = self.view_of(&n);
            groups::assign(elements_mut(&mut self.theme, self.layer), &mut self.sel, &[idx], &n, view);
            return;
        }
        if cur.is_empty() {
            return;
        }
        // Which view of the card shows this element.
        let count = config::view_count(elements(&self.theme, self.layer), &cur);
        if count > 1 {
            let mut view = elements(&self.theme, self.layer)[idx].view;
            let old = view;
            let name = |v: u32| if v == 0 { tr("All views").to_string() } else { trf("View {}", &[&v]) };
            ui.horizontal(|ui| {
                ui.label(tr("Visible in"));
                egui::ComboBox::from_id_salt("el_view").selected_text(name(view)).show_ui(ui, |ui| {
                    for v in 0..=count {
                        ui.selectable_value(&mut view, v, name(v));
                    }
                });
            });
            if view != old {
                elements_mut(&mut self.theme, self.layer)[idx].view = view;
                if view > 0 {
                    self.show_view(&cur, view);
                }
            }
        }
        self.view_tabs(ui, &cur);
    }

    fn align(&mut self, k: &str) {
        // Locked groups are aligned as one piece.
        let mut b: Vec<(Vec<usize>, [f32; 4])> = Vec::new();
        {
            let list = elements(&self.theme, self.layer);
            for &i in &self.sel {
                if b.iter().any(|(u, _)| u.contains(&i)) {
                    continue;
                }
                let u = groups::unit(list, i);
                if let Some(bb) = self.visible_box(&u) {
                    b.push((u, bb));
                }
            }
        }
        if b.is_empty() {
            return;
        }
        let minx = b.iter().map(|x| x.1[0]).fold(f32::MAX, f32::min);
        let maxx = b.iter().map(|x| x.1[0] + x.1[2]).fold(f32::MIN, f32::max);
        let miny = b.iter().map(|x| x.1[1]).fold(f32::MAX, f32::min);
        let maxy = b.iter().map(|x| x.1[1] + x.1[3]).fold(f32::MIN, f32::max);
        let list = elements_mut(&mut self.theme, self.layer);
        for (unit, bb) in b {
            let (dx, dy) = match k {
                "l" => (minx - bb[0], 0.0),
                "r" => (maxx - (bb[0] + bb[2]), 0.0),
                "c" => ((minx + maxx) / 2.0 - (bb[0] + bb[2] / 2.0), 0.0),
                "t" => (0.0, miny - bb[1]),
                "b" => (0.0, maxy - (bb[1] + bb[3])),
                _ => (0.0, (miny + maxy) / 2.0 - (bb[1] + bb[3] / 2.0)),
            };
            for i in unit {
                list[i].x += dx.round();
                list[i].y += dy.round();
            }
        }
    }

    fn sensor_browser(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(tr("Search sensors (e.g. temp, gpu0, vol.c)")).desired_width(f32::INFINITY));
        });
        ui.weak(tr("Drag a sensor onto the canvas. Double-click adds it as text."));
        let pawn = self.snap.read().unwrap().get("pawnio.status").filter(|s| s.raw != "Active").map(|s| s.format(&Default::default()));
        if let Some(st) = pawn {
            ui.add_space(4.0);
            ui.colored_label(
                Color32::from_rgb(255, 180, 80),
                trf("CPU temperatures and motherboard sensors are off: {}. Right-click the panel → \"Restart as administrator\" (needs the free PawnIO driver).", &[&st]),
            );
        }
        ui.add_space(4.0);
        let f = self.filter.to_lowercase();
        let rows: Vec<(String, String, String, String)> = {
            let s = self.snap.read().unwrap();
            s.list
                .iter()
                .filter(|x| f.is_empty() || x.id.to_lowercase().contains(&f) || x.name.to_lowercase().contains(&f) || x.group.to_lowercase().contains(&f))
                .map(|x| (x.group.clone(), x.id.clone(), x.name.clone(), x.format(&Default::default())))
                .collect()
        };
        let mut groups: Vec<String> = Vec::new();
        for r in &rows {
            if !groups.contains(&r.0) {
                groups.push(r.0.clone());
            }
        }
        let mut add: Option<String> = None;
        let mut assign: Option<String> = None;
        let has_sel = self.sel.len() == 1;
        for g in groups {
            let count = rows.iter().filter(|r| r.0 == g).count();
            egui::CollapsingHeader::new(format!("{g}  ({count})")).default_open(!f.is_empty() || count < 40).show(ui, |ui| {
                for (_, id, name, val) in rows.iter().filter(|r| r.0 == g) {
                    let resp = ui
                        .dnd_drag_source(ui.scope_id().with(("sensor", id)), SensorDrag(id.clone()), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(id).monospace().color(Color32::from_rgb(140, 210, 255)));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(egui::RichText::new(val).strong());
                                });
                            });
                        })
                        .response
                        .on_hover_text(name);
                    if resp.double_clicked() {
                        add = Some(id.clone());
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr("Add as text")).clicked() {
                            add = Some(id.clone());
                            ui.close();
                        }
                        if has_sel && ui.button(tr("Use in selected element")).clicked() {
                            assign = Some(id.clone());
                            ui.close();
                        }
                        if ui.button(trf("Copy {}", &[&format!("{{{id}}}")])).clicked() {
                            ui.ctx().copy_text(format!("{{{id}}}"));
                            ui.close();
                        }
                    });
                }
            });
        }
        if let Some(id) = add {
            let c = Pos2::new(self.theme.width / 2.0, self.theme.height / 2.0);
            self.drop_sensor(&id, c, None);
        }
        if let Some(id) = assign {
            let i = self.sel[0];
            self.drop_sensor(&id, Pos2::ZERO, Some(i));
        }
    }

    /// Creates a text element for the sensor, or connects it to `target`.
    fn drop_sensor(&mut self, id: &str, at: Pos2, target: Option<usize>) {
        let layer = self.layer;
        let list = elements_mut(&mut self.theme, layer);
        if let Some(e) = target.and_then(|i| list.get_mut(i)) {
            e.sensor = id.to_string();
            if e.kind == "text" {
                if e.text.matches('{').count() <= 1 {
                    e.text = format!("{{{id}}}");
                } else {
                    e.text.push_str(&format!(" {{{id}}}"));
                }
            }
            self.sel = vec![target.unwrap()];
            self.reveal = Some(e.group.clone());
            self.say(trf("Connected {}", &[&id]));
            return;
        }
        let e = Element { kind: "text".into(), x: at.x.round(), y: at.y.round(), text: format!("{{{id}}}"), sensor: id.to_string(), size: 28.0, ..Default::default() };
        list.push(e);
        self.sel = vec![list.len() - 1];
        self.tab = Tab::Properties;
    }

    fn screens(&mut self, ui: &mut egui::Ui) {
        ui.label(tr("Which theme each screen shows (monix.json). In Live mode, changes show at once."));
        ui.add_space(6.0);
        if ui.button(tr("⟳ Detect screens")).clicked() {
            self.monitors = monitors::list();
        }
        for m in &self.monitors {
            ui.weak(format!("{}: {} {}×{}{}", m.number, if m.name.is_empty() { &m.device } else { &m.name }, m.w, m.h, if m.primary { tr(" (primary)") } else { "" }));
        }
        ui.add_space(8.0);
        let themes = self.themes.clone();
        let mons = self.monitors.clone();
        let mut remove = None;
        let shown = self.cfg.panels.get(self.screen).map(|p| p.theme.clone());
        let n = self.cfg.panels.len();
        for (i, p) in self.cfg.panels.iter_mut().enumerate() {
            egui::CollapsingHeader::new(format!("Panel {}: {} → {}", i + 1, p.theme, p.monitor)).id_salt(("panel", i)).default_open(true).show(ui, |ui| {
                egui::Grid::new(("pgrid", i)).num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                    ui.label(tr("Enabled"));
                    ui.checkbox(&mut p.enabled, "");
                    ui.end_row();
                    ui.label(tr("Theme"));
                    egui::ComboBox::from_id_salt(("ptheme", i)).selected_text(&p.theme).show_ui(ui, |ui| {
                        for t in &themes {
                            ui.selectable_value(&mut p.theme, t.clone(), t);
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Screen"));
                    let label = mons
                        .iter()
                        .find(|m| m.number.to_string() == p.monitor)
                        .map(|m| format!("{}: {} {}×{}", m.number, m.name, m.w, m.h))
                        .unwrap_or_else(|| p.monitor.clone());
                    egui::ComboBox::from_id_salt(("pmon", i)).selected_text(label).width(190.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut p.monitor, "auto".into(), tr("auto (smallest secondary)"));
                        ui.selectable_value(&mut p.monitor, "primary".into(), tr("primary"));
                        for m in &mons {
                            ui.selectable_value(&mut p.monitor, m.number.to_string(), format!("{}: {} {}×{}", m.number, m.name, m.w, m.h));
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Rotation"));
                    egui::ComboBox::from_id_salt(("prot", i)).selected_text(format!("{}°", p.rotation)).show_ui(ui, |ui| {
                        for r in [0, 90, 180, 270] {
                            ui.selectable_value(&mut p.rotation, r, format!("{r}°"));
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Fit"));
                    combo(ui, ("pfit", i), &mut p.fit, &[("contain", tr("Keep proportions")), ("stretch", tr("Stretch"))]);
                    ui.end_row();
                    ui.label(tr("Always on top"));
                    ui.checkbox(&mut p.topmost, "");
                    ui.end_row();
                    ui.label(tr("Page change"));
                    combo(ui, ("ppage", i), &mut p.page_change, &[("auto", tr("Automatic (slider)")), ("manual", tr("Manual (tap, swipe or click)"))]);
                    ui.end_row();
                    ui.label(tr("Area"));
                    let mut custom = p.width.is_some();
                    if ui.checkbox(&mut custom, tr("Custom area inside the screen")).changed() {
                        if custom {
                            p.width = Some(800);
                            p.height = Some(480);
                        } else {
                            p.width = None;
                            p.height = None;
                            p.x = 0;
                            p.y = 0;
                        }
                    }
                    ui.end_row();
                    if let (Some(w), Some(h)) = (&mut p.width, &mut p.height) {
                        ui.label("");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut p.x).prefix("x "));
                            ui.add(egui::DragValue::new(&mut p.y).prefix("y "));
                        });
                        ui.end_row();
                        ui.label("");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(w).range(16..=16384).prefix("w "));
                            ui.add(egui::DragValue::new(h).range(16..=16384).prefix("h "));
                        });
                        ui.end_row();
                    }
                });
                if n > 1 && ui.button(tr("Remove panel")).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.cfg.panels.remove(i);
            if i < self.screen || self.screen >= self.cfg.panels.len() {
                self.screen = self.screen.saturating_sub(1);
            }
        }
        // A new theme for the panel being edited (or another panel taking its
        // place) opens in the editor too.
        let now = self.cfg.panels.get(self.screen).map(|p| p.theme.clone());
        if let Some(t) = now.filter(|t| Some(t) != shown.as_ref() && self.themes.contains(t)) {
            self.request_switch(t);
        }
        ui.add_space(6.0);
        if ui.button(tr("+ Add panel")).clicked() {
            self.cfg.panels.push(PanelCfg { theme: self.theme_name.clone(), ..Default::default() });
        }
        ui.add_space(10.0);
        ui.separator();
        egui::Grid::new("global").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label(tr("Refresh"));
            ui.add(egui::DragValue::new(&mut self.cfg.update_ms).range(100..=60000).suffix(" ms"));
            ui.end_row();
            ui.label(tr("Renderer"));
            combo(ui, "renderer", &mut self.cfg.renderer, &[("software", tr("Software (least memory)")), ("gpu", "GPU")]);
            ui.end_row();
            ui.label(tr("Language"));
            let mut langs = vec![("auto", tr("Automatic (Windows)"))];
            langs.extend(i18n::LANGUAGES);
            if combo(ui, "language", &mut self.cfg.language, &langs) {
                // The editor switches at once; panels switch when applied.
                i18n::set(&self.cfg.language);
            }
            ui.end_row();
        });
        ui.add_space(8.0);
        self.apply_button(ui);
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(avail, Sense::click_and_drag());
        let painter = ui.painter_at(avail);
        painter.rect_filled(avail, 0.0, Color32::from_rgb(24, 26, 30));

        let (tw, th) = (self.theme.width.max(1.0), self.theme.height.max(1.0));
        let fit = ((avail.width() - 40.0) / tw).min((avail.height() - 40.0) / th).max(0.05);

        // Ctrl+wheel zoom around the cursor; middle drag pans.
        if resp.hovered() {
            let (zd, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if zd != 1.0 {
                let old = fit * self.zoom;
                self.zoom = (self.zoom * zd).clamp(0.25, 6.0);
                if let Some(p) = resp.hover_pos() {
                    let new = fit * self.zoom;
                    let c = avail.center() + self.pan;
                    let rel = (p - c) / old;
                    self.pan += rel * old - rel * new;
                }
            } else if scroll != Vec2::ZERO {
                self.pan += scroll;
            }
        }
        let scale = fit * self.zoom;
        let size = Vec2::new(tw * scale, th * scale);
        let origin = avail.center() + self.pan - size / 2.0;
        let canvas = Rect::from_min_size(origin, size);
        #[cfg(test)]
        {
            self.canvas_at = (origin, scale);
        }
        let to_theme = |p: Pos2| Pos2::new((p.x - origin.x) / scale, (p.y - origin.y) / scale);
        let to_screen = |x: f32, y: f32| Pos2::new(origin.x + x * scale, origin.y + y * scale);

        // Render with the real engine at screen resolution.
        let ppp = ui.ctx().pixels_per_point();
        let px = ((size.x * ppp).round().clamp(1.0, 4096.0) as u32, (size.y * ppp).round().clamp(1.0, 4096.0) as u32);
        let tick = self.snap.read().unwrap().tick;
        let page = match self.layer {
            Layer::Page(p) => p,
            Layer::Overlay => self.preview_page,
        };
        let before = self.views.clone();
        config::prune_views(&mut self.views, &self.theme.overlay, &self.theme.pages);
        if self.views != before {
            self.rendered = None;
        }
        let stale = match &self.rendered {
            // Liquid glass also moves here, at an easy pace.
            Some(_) if self.theme.is_glass() && self.painted.elapsed().as_millis() >= 60 => true,
            Some((t, k, s, pg)) => *k != tick || *s != px || *pg != page || *t != self.theme,
            None => true,
        };
        if self.theme.is_glass() && ui.input(|i| i.focused) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
        }
        if stale {
            self.painted = Instant::now();
            // Glass shows what its own screen has behind.
            self.r.screen = self.cfg.panels.get(self.screen).and_then(|p| {
                let m = crate::monitors::pick(&self.monitors, &p.monitor)?;
                let (x, y) = (m.x + p.x, m.y + p.y);
                Some(windows::Win32::Foundation::RECT { left: x, top: y, right: x + p.width.unwrap_or(m.w - p.x), bottom: y + p.height.unwrap_or(m.h - p.y) })
            });
            let pages = self.theme.page_list();
            let snap = self.snap.read().unwrap();
            let frame = Frame {
                theme: &self.theme,
                pages: &pages,
                page: page.min(pages.len().saturating_sub(1)),
                transition: None,
                rotation: 0,
                contain: false,
                snap: &snap,
                views: &self.views,
                error: None,
                fresh: true,
                beat: 0,
            };
            if let Some(rgba) = self.r.draw_to_rgba(&self.gfx, &frame, px.0, px.1) {
                let img = egui::ColorImage::from_rgba_premultiplied([px.0 as usize, px.1 as usize], &rgba);
                match &mut self.tex {
                    Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                    None => self.tex = Some(ui.ctx().load_texture("canvas", img, egui::TextureOptions::LINEAR)),
                }
            }
            drop(snap);
            self.rendered = Some((self.theme.clone(), tick, px, page));
        }
        painter.rect_filled(canvas.expand(1.0), 0.0, Color32::from_black_alpha(160));
        if let Some(t) = &self.tex {
            painter.image(t.id(), canvas, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        if self.show_grid && self.grid >= 1.0 && self.grid * scale >= 6.0 {
            let c = Color32::from_white_alpha(18);
            let mut x = 0.0;
            while x <= tw {
                painter.line_segment([to_screen(x, 0.0), to_screen(x, th)], Stroke::new(1.0, c));
                x += self.grid * (8.0 / (self.grid * scale)).ceil().max(1.0);
            }
            let mut y = 0.0;
            while y <= th {
                painter.line_segment([to_screen(0.0, y), to_screen(tw, y)], Stroke::new(1.0, c));
                y += self.grid * (8.0 / (self.grid * scale)).ceil().max(1.0);
            }
        }

        // Bounds of the editable layer, for hit testing.
        {
            let snap = self.snap.read().unwrap();
            let list = elements(&self.theme, self.layer).clone();
            self.bounds = list.iter().map(|e| self.r.element_bounds(&self.gfx, &self.theme, e, &snap)).collect();
            let key = self.view_key();
            self.vis = list.iter().map(|e| config::shown(e, key, &self.views)).collect();
        }
        let list = elements(&self.theme, self.layer).clone();
        let vis = self.vis.clone();
        let hit = |p: Pos2, bounds: &[[f32; 4]]| -> Option<usize> {
            (0..bounds.len()).rev().find(|&i| {
                let b = bounds[i];
                vis[i] && p.x >= b[0] - 3.0 && p.x <= b[0] + b[2] + 3.0 && p.y >= b[1] - 3.0 && p.y <= b[1] + b[3] + 3.0
            })
        };
        let handle_pts = |i: usize, b: [f32; 4]| -> Vec<Pos2> {
            if list.get(i).map(|e| e.kind == "line").unwrap_or(false) {
                let e = &list[i];
                vec![to_screen(e.x, e.y), to_screen(e.x + e.w, e.y + e.h)]
            } else {
                let (x0, y0, x1, y1) = (b[0], b[1], b[0] + b[2], b[1] + b[3]);
                let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                [(x0, y0), (xm, y0), (x1, y0), (x1, ym), (x1, y1), (xm, y1), (x0, y1), (x0, ym)].iter().map(|&(x, y)| to_screen(x, y)).collect()
            }
        };

        // Sensor dropped from the browser.
        if let Some(payload) = resp.dnd_release_payload::<SensorDrag>() {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let tp = to_theme(p);
                let target = hit(tp, &self.bounds).filter(|&i| list[i].kind != "pages" && list[i].kind != "image");
                self.drop_sensor(&payload.0, tp, target);
            }
        }

        let pointer = ui.input(|i| i.pointer.interact_pos());
        let shift = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        if resp.drag_started_by(egui::PointerButton::Middle) || (resp.drag_started_by(egui::PointerButton::Primary) && ui.input(|i| i.key_down(Key::Space))) {
            if let Some(p) = pointer {
                self.drag = Some(Drag { kind: DragKind::Pan, start: p, orig: Vec::new(), bounds: [self.pan.x, self.pan.y, 0.0, 0.0], sel_box: [0.0; 4], targets: Vec::new() });
            }
        } else if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = pointer {
                let tp = to_theme(p);
                // A handle of the single selected element?
                let mut kind = None;
                if self.sel.len() == 1 && !groups::locked(&list, self.sel[0]) {
                    let i = self.sel[0];
                    if let Some(b) = self.bounds.get(i) {
                        for (h, hp) in handle_pts(i, *b).iter().enumerate() {
                            if hp.distance(p) <= 7.0 {
                                kind = Some(DragKind::Resize(h as u8));
                            }
                        }
                    }
                }
                if kind.is_none() {
                    match hit(tp, &self.bounds) {
                        Some(i) => {
                            if shift {
                                if !self.sel.contains(&i) {
                                    self.sel.push(i);
                                }
                            } else if !self.sel.contains(&i) {
                                self.sel = vec![i];
                            }
                            // Locked groups always move as one piece.
                            self.sel = groups::expand(&list, &self.sel);
                            kind = Some(DragKind::Move);
                        }
                        None => {
                            if !shift {
                                self.sel.clear();
                            }
                            kind = Some(DragKind::Marquee);
                        }
                    }
                }
                let kind = kind.unwrap();
                let mut orig: Vec<(usize, Element)> = self.sel.iter().filter_map(|&i| list.get(i).map(|e| (i, e.clone()))).collect();
                let bounds = self.sel.first().and_then(|&i| self.bounds.get(i).copied()).unwrap_or([0.0; 4]);
                // Auto-sized text becomes a box when resized.
                if let DragKind::Resize(_) = kind {
                    if let Some((_, e)) = orig.first_mut() {
                        if e.kind == "text" && (e.w <= 0.0 || e.h <= 0.0) {
                            e.x = bounds[0];
                            e.w = bounds[2];
                            e.h = bounds[3];
                        }
                        if e.kind == "image" && (e.w <= 0.0 || e.h <= 0.0) {
                            e.w = bounds[2];
                            e.h = bounds[3];
                        }
                    }
                }
                // Selection box and the other elements (both layers) for smart guides.
                let sel_box = self.visible_box(&self.sel).unwrap_or([0.0; 4]);
                let mut targets: Vec<[f32; 4]> = self.bounds.iter().enumerate().filter(|(i, _)| vis[*i] && !self.sel.contains(i)).map(|(_, b)| *b).collect();
                let other = match self.layer {
                    Layer::Overlay => Layer::Page(self.preview_page),
                    Layer::Page(_) => Layer::Overlay,
                };
                {
                    let snap = self.snap.read().unwrap();
                    let key = if let Layer::Page(p) = other { p } else { config::OVERLAY };
                    for e in elements(&self.theme, other).iter().filter(|e| config::shown(e, key, &self.views)) {
                        targets.push(self.r.element_bounds(&self.gfx, &self.theme, e, &snap));
                    }
                }
                targets.retain(|t| t[2] > 0.5 || t[3] > 0.5);
                self.drag = Some(Drag { kind, start: tp, orig, bounds, sel_box, targets });
            }
        } else if resp.clicked() {
            if let Some(p) = pointer {
                let tp = to_theme(p);
                match hit(tp, &self.bounds) {
                    Some(i) if shift => {
                        let unit = groups::unit(&list, i);
                        if self.sel.contains(&i) {
                            self.sel.retain(|s| !unit.contains(s));
                        } else {
                            self.sel.extend(unit);
                            self.sel = groups::expand(&list, &self.sel);
                        }
                    }
                    Some(i) => {
                        // Double-click reaches one element inside a locked group.
                        if resp.double_clicked() {
                            self.sel = vec![i];
                            self.reveal = Some(list[i].group.clone());
                        } else {
                            self.sel = groups::unit(&list, i);
                        }
                        self.tab = Tab::Properties;
                    }
                    None => self.sel.clear(),
                }
            }
        }

        let mut marquee: Option<Rect> = None;
        self.guides.clear();
        self.gaps.clear();
        let free = ui.input(|i| i.modifiers.alt); // Alt: no snapping at all
        let smart = self.smart && !free;
        let thr = 6.0 / scale;
        if let (Some(d), Some(p)) = (self.drag.take(), pointer) {
            let tp = to_theme(p);
            let (dx, dy) = (tp.x - d.start.x, tp.y - d.start.y);
            let layer = self.layer;
            match &d.kind {
                DragKind::Pan => self.pan = Vec2::new(d.bounds[0], d.bounds[1]) + (p - d.start),
                DragKind::Move => {
                    let b = d.sel_box;
                    let (mut sdx, mut sdy) = (dx, dy);
                    let (mut sx, mut sy) = (false, false);
                    if smart {
                        // Smart guides: edges/centers of other elements and the screen, even spacing.
                        let lx = snap_lines(&d.targets, tw, th, true);
                        let ly = snap_lines(&d.targets, tw, th, false);
                        let nb = [b[0] + dx, b[1] + dy, b[2], b[3]];
                        if let Some(o) = closest(best_line(&[nb[0], nb[0] + nb[2] / 2.0, nb[0] + nb[2]], &lx, thr), best_gap(nb, &d.targets, true, thr)) {
                            sdx += o;
                            sx = true;
                        }
                        if let Some(o) = closest(best_line(&[nb[1], nb[1] + nb[3] / 2.0, nb[1] + nb[3]], &ly, thr), best_gap(nb, &d.targets, false, thr)) {
                            sdy += o;
                            sy = true;
                        }
                        let fb = [b[0] + sdx, b[1] + sdy, b[2], b[3]];
                        self.guides = guides_for(fb, &lx, &ly);
                        self.gaps = gap_marks(fb, &d.targets);
                    }
                    // Otherwise the grid: snap the anchor of the first element.
                    if let Some((_, e)) = d.orig.first() {
                        if !sx {
                            sdx = if free { dx.round() } else { self.snap(e.x + dx) - e.x };
                        }
                        if !sy {
                            sdy = if free { dy.round() } else { self.snap(e.y + dy) - e.y };
                        }
                    }
                    let list = elements_mut(&mut self.theme, layer);
                    for (i, o) in &d.orig {
                        if let Some(e) = list.get_mut(*i) {
                            e.x = tidy(o.x + sdx);
                            e.y = tidy(o.y + sdy);
                        }
                    }
                }
                DragKind::Resize(h) => {
                    let h = *h;
                    let grid = self.grid;
                    let lx = snap_lines(&d.targets, tw, th, true);
                    let ly = snap_lines(&d.targets, tw, th, false);
                    let snap_to = |v: f32, lines: &[SnapLine]| -> f32 {
                        if free {
                            return v.round();
                        }
                        if smart {
                            if let Some(o) = best_line(&[v], lines, thr) {
                                return tidy(v + o);
                            }
                        }
                        if grid >= 1.0 { (v / grid).round() * grid } else { v.round() }
                    };
                    let sxf = |v: f32| snap_to(v, &lx);
                    let syf = |v: f32| snap_to(v, &ly);
                    if let Some((i, o)) = d.orig.first() {
                        let list = elements_mut(&mut self.theme, layer);
                        if let Some(e) = list.get_mut(*i) {
                            if o.kind == "line" {
                                if h == 0 {
                                    e.x = sxf(o.x + dx);
                                    e.y = syf(o.y + dy);
                                    e.w = o.x + o.w - e.x;
                                    e.h = o.y + o.h - e.y;
                                } else {
                                    e.w = sxf(o.x + o.w + dx) - o.x;
                                    e.h = syf(o.y + o.h + dy) - o.y;
                                }
                            } else {
                                let (mut x0, mut y0, mut x1, mut y1) = (o.x, o.y, o.x + o.w, o.y + o.h);
                                if matches!(h, 0 | 6 | 7) {
                                    x0 = sxf(x0 + dx).min(x1 - 2.0);
                                }
                                if matches!(h, 2 | 3 | 4) {
                                    x1 = sxf(x1 + dx).max(x0 + 2.0);
                                }
                                if matches!(h, 0 | 1 | 2) {
                                    y0 = syf(y0 + dy).min(y1 - 2.0);
                                }
                                if matches!(h, 4 | 5 | 6) {
                                    y1 = syf(y1 + dy).max(y0 + 2.0);
                                }
                                // Shift keeps the aspect ratio (gauges, images, circles).
                                if ui.input(|i| i.modifiers.shift) && o.w > 0.0 && o.h > 0.0 {
                                    let ratio = o.w / o.h;
                                    let (w, hh) = (x1 - x0, y1 - y0);
                                    if w / hh > ratio {
                                        let nw = hh * ratio;
                                        if matches!(h, 0 | 6 | 7) { x0 = x1 - nw } else { x1 = x0 + nw }
                                    } else {
                                        let nh = w / ratio;
                                        if matches!(h, 0 | 1 | 2) { y0 = y1 - nh } else { y1 = y0 + nh }
                                    }
                                }
                                e.x = x0;
                                e.y = y0;
                                e.w = x1 - x0;
                                e.h = y1 - y0;
                                if o.kind == "text" {
                                    e.align = if o.w <= 0.0 { "left".into() } else { o.align.clone() };
                                }
                            }
                            if smart {
                                let fb = if e.kind == "line" {
                                    [e.x.min(e.x + e.w), e.y.min(e.y + e.h), e.w.abs(), e.h.abs()]
                                } else {
                                    [e.x, e.y, e.w, e.h]
                                };
                                self.guides = guides_for(fb, &lx, &ly);
                            }
                        }
                    }
                }
                DragKind::Marquee => {
                    let r = Rect::from_two_pos(to_screen(d.start.x, d.start.y), p);
                    marquee = Some(r);
                    let (a, b) = (d.start, tp);
                    let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
                    let inside: Vec<usize> = self
                        .bounds
                        .iter()
                        .enumerate()
                        .filter(|(i, bb)| vis[*i] && bb[0] < x1 && bb[0] + bb[2] > x0 && bb[1] < y1 && bb[1] + bb[3] > y0)
                        .map(|(i, _)| i)
                        .collect();
                    if (x1 - x0) * scale > 3.0 || (y1 - y0) * scale > 3.0 {
                        if !shift {
                            self.sel = inside;
                        } else {
                            for i in inside {
                                if !self.sel.contains(&i) {
                                    self.sel.push(i);
                                }
                            }
                        }
                        self.sel = groups::expand(&list, &self.sel);
                    }
                }
            }
            let still = ui.input(|i| i.pointer.any_down());
            if still {
                self.drag = Some(d);
            }
        }

        // Selection overlay.
        let hover = resp.hover_pos().and_then(|p| hit(to_theme(p), &self.bounds));
        if let Some(i) = hover {
            if !self.sel.contains(&i) && self.drag.is_none() {
                if let Some(b) = self.visible_box(&groups::unit(&list, i)) {
                    let r = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[0] + b[2], b[1] + b[3]));
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_white_alpha(90)), StrokeKind::Outside);
                }
            }
        }
        // Whole groups get one outline with their name; the rest, one each.
        let mut in_group: Vec<usize> = Vec::new();
        for name in groups::names(&list) {
            let m = groups::members(&list, &name);
            if self.sel.len() < 2 || !m.iter().all(|i| self.sel.contains(i)) {
                continue;
            }
            if let Some(b) = self.visible_box(&m) {
                let r = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[0] + b[2], b[1] + b[3]));
                painter.rect_stroke(r, 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
                let lock = if list[m[0]].locked { "🔒 " } else { "" };
                let info = format!("{lock}{name}  {:.0}, {:.0}  {:.0}×{:.0}", b[0], b[1], b[2], b[3]);
                painter.text(r.left_top() - Vec2::new(0.0, 6.0), egui::Align2::LEFT_BOTTOM, info, egui::FontId::proportional(11.0), ACCENT);
            }
            in_group.extend(m);
        }
        for &i in self.sel.iter().filter(|&&i| vis.get(i) == Some(&true)) {
            let Some(b) = self.bounds.get(i) else { continue };
            let r = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[0] + b[2], b[1] + b[3]));
            if in_group.contains(&i) {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, ACCENT.gamma_multiply(0.3)), StrokeKind::Outside);
                continue;
            }
            painter.rect_stroke(r, 0.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
            if self.sel.len() == 1 && !groups::locked(&list, i) {
                for hp in handle_pts(i, *b) {
                    let hr = Rect::from_center_size(hp, Vec2::splat(8.0));
                    painter.rect_filled(hr, 1.0, Color32::WHITE);
                    painter.rect_stroke(hr, 1.0, Stroke::new(1.0, ACCENT), StrokeKind::Outside);
                }
                let e = &list[i];
                let info = format!("{}  {:.0}, {:.0}  {:.0}×{:.0}", e.kind, e.x, e.y, b[2], b[3]);
                painter.text(r.left_top() - Vec2::new(0.0, 6.0), egui::Align2::LEFT_BOTTOM, info, egui::FontId::proportional(11.0), ACCENT);
            }
        }
        // What the pointer is over in the layer list. Dashed when it belongs to
        // a card view that is not the open one.
        let seen = self.visible_box(&self.hot);
        if let Some(b) = seen.or_else(|| union(self.hot.iter().filter_map(|&i| self.bounds.get(i).copied()))) {
            let r = Rect::from_min_max(to_screen(b[0], b[1]), to_screen(b[0] + b[2], b[1] + b[3])).expand(1.0);
            painter.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.18));
            if seen.is_some() {
                painter.rect_stroke(r, 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
            } else {
                let path = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                painter.extend(egui::Shape::dashed_line(&path, Stroke::new(2.0, ACCENT), 6.0, 4.0));
            }
        }
        // Smart guides and even-spacing markers.
        let gc = Color32::from_rgb(255, 64, 160);
        for g in &self.guides {
            let (a, b) = if g.vertical { (to_screen(g.pos, g.from), to_screen(g.pos, g.to)) } else { (to_screen(g.from, g.pos), to_screen(g.to, g.pos)) };
            painter.line_segment([a, b], Stroke::new(1.0, gc));
        }
        for (a, b, size) in &self.gaps {
            let (a, b) = (to_screen(a.x, a.y), to_screen(b.x, b.y));
            painter.line_segment([a, b], Stroke::new(1.0, gc));
            let n = if (a.x - b.x).abs() > (a.y - b.y).abs() { Vec2::new(0.0, 4.0) } else { Vec2::new(4.0, 0.0) };
            for p in [a, b] {
                painter.line_segment([p - n, p + n], Stroke::new(1.0, gc));
            }
            let mid = a + (b - a) / 2.0;
            let label = format!("{:.0}", size);
            let galley = painter.layout_no_wrap(label, egui::FontId::proportional(10.0), Color32::WHITE);
            let r = Rect::from_center_size(mid, galley.size() + Vec2::new(6.0, 2.0));
            painter.rect_filled(r, 3.0, gc);
            painter.galley(r.min + Vec2::new(3.0, 1.0), galley, Color32::WHITE);
        }
        if let Some(m) = marquee {
            painter.rect_filled(m, 0.0, Color32::from_rgba_unmultiplied(0, 200, 255, 24));
            painter.rect_stroke(m, 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
        }
        if resp.dnd_hover_payload::<SensorDrag>().is_some() {
            painter.rect_stroke(canvas, 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
        }
        let layer_name = match self.layer {
            Layer::Overlay => tr("Editing: Overlay (shown on every page)").to_string(),
            Layer::Page(p) => trf("Editing: page {} of {}", &[&(p + 1), &self.theme.pages.len()]),
        };
        painter.text(avail.left_top() + Vec2::new(10.0, 8.0), egui::Align2::LEFT_TOP, layer_name, egui::FontId::proportional(12.0), Color32::from_white_alpha(140));
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut nt) = self.new_theme.take() {
            let mut open = true;
            let mut create = false;
            egui::Window::new(if nt.copy_from.is_some() { tr("Duplicate theme") } else { tr("New theme") })
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::Grid::new("nt").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                        ui.label(tr("Name"));
                        ui.text_edit_singleline(&mut nt.name);
                        ui.end_row();
                        if nt.copy_from.is_none() {
                            ui.label(tr("Size"));
                            ui.horizontal(|ui| {
                                ui.add(egui::DragValue::new(&mut nt.w).range(16.0..=8192.0));
                                ui.label("×");
                                ui.add(egui::DragValue::new(&mut nt.h).range(16.0..=8192.0));
                            });
                            ui.end_row();
                            ui.label("");
                            egui::ComboBox::from_id_salt("ntsize").selected_text(tr("Common sizes…")).show_ui(ui, |ui| {
                                for m in &self.monitors {
                                    if ui.selectable_label(false, trf("{} × {}  (screen {}: {})", &[&m.w, &m.h, &m.number, &m.name])).clicked() {
                                        (nt.w, nt.h) = (m.w as f32, m.h as f32);
                                    }
                                }
                                for (w, h) in SIZES {
                                    if ui.selectable_label(false, format!("{w} × {h}")).clicked() {
                                        (nt.w, nt.h) = (*w, *h);
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr("Create")).clicked() {
                            create = true;
                        }
                    });
                });
            if create {
                match self.create_theme(&nt) {
                    Ok(slug) => {
                        self.themes = list_themes(&self.root);
                        self.request_switch(slug);
                    }
                    Err(e) => {
                        self.say(e);
                        self.new_theme = Some(nt);
                    }
                }
            } else if open {
                self.new_theme = Some(nt);
            }
        }

        if let Some(p) = self.pending.take() {
            let mut keep = true;
            let mut choice = None;
            egui::Window::new(tr("Unsaved changes")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.label(trf("Save the changes to \"{}\"?", &[&self.theme_name]));
                ui.horizontal(|ui| {
                    if ui.button(tr("Save")).clicked() {
                        choice = Some(true);
                    }
                    if ui.button(tr("Discard")).clicked() {
                        choice = Some(false);
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if let Some(save) = choice {
                let closing = matches!(p, Pending::Close);
                if save {
                    if self.dirty() {
                        self.save();
                    }
                    if closing && self.cfg != self.cfg_saved {
                        self.save_config();
                    }
                    // Not saved: stay here, with the reason in the status bar.
                    if self.dirty() || (closing && self.cfg != self.cfg_saved) {
                        return;
                    }
                } else {
                    self.theme = self.saved.clone();
                    if closing {
                        self.cfg = self.cfg_saved.clone();
                    }
                }
                match p {
                    Pending::Switch(name) => self.open_theme(&name),
                    Pending::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                }
            } else if keep {
                self.pending = Some(p);
            }
        }
    }
}

const SIZES: &[(f32, f32)] = &[
    (1024.0, 600.0),
    (800.0, 480.0),
    (1280.0, 480.0),
    (1920.0, 480.0),
    (1920.0, 440.0),
    (480.0, 320.0),
    (320.0, 240.0),
    (1280.0, 800.0),
    (1920.0, 1080.0),
    (2560.0, 720.0),
    (480.0, 1920.0),
];

fn combo(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut String, options: &[(&str, &str)]) -> bool {
    let mut changed = false;
    let label = options.iter().find(|o| o.0 == value).map(|o| o.1).unwrap_or(value.as_str()).to_string();
    egui::ComboBox::from_id_salt(id).selected_text(label).show_ui(ui, |ui| {
        for (v, l) in options {
            if ui.selectable_label(value == v, *l).clicked() {
                *value = v.to_string();
                changed = true;
            }
        }
    });
    changed
}

fn color_field(ui: &mut egui::Ui, id: &str, value: &mut String) {
    ui.horizontal(|ui| {
        let c = to_c32(value);
        let mut rgba = [c.r(), c.g(), c.b(), c.a()];
        if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
            *value = hex(rgba);
        }
        ui.add(egui::TextEdit::singleline(value).id_salt(id).desired_width(86.0).font(egui::TextStyle::Monospace));
    });
}

fn opt_color(ui: &mut egui::Ui, id: &str, value: &mut Option<String>) {
    ui.horizontal(|ui| {
        let mut on = value.is_some();
        if ui.checkbox(&mut on, "").on_hover_text(tr("Off = default")).changed() {
            *value = on.then(|| "#FFFFFF".to_string());
        }
        if let Some(v) = value {
            color_field(ui, id, v);
        } else {
            ui.weak(tr("default"));
        }
    });
}

fn opt_num(ui: &mut egui::Ui, value: &mut Option<f64>) {
    ui.horizontal(|ui| {
        let mut auto = value.is_none();
        if ui.checkbox(&mut auto, tr("auto")).changed() {
            *value = if auto { None } else { Some(0.0) };
        }
        if let Some(v) = value {
            ui.add(egui::DragValue::new(v).speed(0.5));
        }
    });
}

/// Family name text field with a picker of installed fonts. Returns true if changed.
fn font_field(ui: &mut egui::Ui, id: &str, value: &mut String, fonts: &[String]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= ui.add(egui::TextEdit::singleline(value).desired_width(130.0).hint_text(tr("theme default"))).changed();
        egui::ComboBox::from_id_salt(id).selected_text("").width(24.0).height(400.0).show_ui(ui, |ui| {
            for f in fonts {
                if ui.selectable_label(value == f, f).clicked() {
                    *value = f.clone();
                    changed = true;
                }
            }
        });
    });
    changed
}

fn sensor_field(ui: &mut egui::Ui, value: &mut String, snap: &Shared) {
    ui.vertical(|ui| {
        ui.add(egui::TextEdit::singleline(value).hint_text(tr("drop a sensor here")).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace));
        if !value.is_empty() {
            let s = snap.read().unwrap();
            match s.get(value) {
                Some(x) => ui.weak(format!("{} = {}", x.name, x.format(&Default::default()))),
                None => ui.colored_label(Color32::from_rgb(255, 170, 80), tr(tr("not found on this PC"))),
            };
        }
    })
    .response
    .dnd_release_payload::<SensorDrag>()
    .map(|p| *value = p.0.clone());
}

fn list_colors(ui: &mut egui::Ui, list: &mut Vec<String>) {
    let mut remove = None;
    for (i, c) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            color_field(ui, &format!("grad{i}"), c);
            if ui.small_button("✕").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    if ui.small_button(tr("+ Color")).clicked() {
        list.push(if list.is_empty() { "#3DDC97".into() } else { "#FF4D5E".into() });
    }
}

fn thresholds(ui: &mut egui::Ui, list: &mut Vec<Threshold>) {
    let mut remove = None;
    for (i, t) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label("≥");
            ui.add(egui::DragValue::new(&mut t.value).speed(0.5));
            color_field(ui, &format!("th{i}"), &mut t.color);
            if ui.small_button("✕").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    if ui.small_button(tr("+ Threshold")).clicked() {
        let v = list.last().map(|t| t.value + 10.0).unwrap_or(80.0);
        list.push(Threshold { value: v, color: "#FF4D5E".into() });
    }
}

/// Uses Windows' own UI fonts: Segoe UI for text, Segoe UI Symbol/Emoji
/// as fallbacks for the icons.
fn install_fonts(ctx: &egui::Context) {
    let dir = PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let mut fonts = egui::FontDefinitions::default();
    for (key, file, first) in [("segoe", "segoeui.ttf", true), ("symbol", "seguisym.ttf", false), ("emoji", "seguiemj.ttf", false)] {
        let Ok(bytes) = std::fs::read(dir.join(file)) else { continue };
        fonts.font_data.insert(key.into(), Arc::new(egui::FontData::from_owned(bytes)));
        for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let list = fonts.families.entry(fam.clone()).or_default();
            if first && fam == egui::FontFamily::Proportional {
                list.insert(0, key.into());
            } else {
                list.push(key.into());
            }
        }
    }
    ctx.set_fonts(fonts);
}

fn open_path(path: &Path) {
    let w: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(w.as_ptr()),
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

/// Native Windows "Open file" dialog. `filter` uses the \0-separated format.
fn open_file_dialog(filter: &str) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let mut buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: windows::core::PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe { GetOpenFileNameW(&mut ofn) }.as_bool().then(|| sensors::from_wide(&buf))
}

#[cfg(test)]
mod snap_tests {
    use super::*;

    // Two cards side by side; a third one dragged nearby.
    const A: [f32; 4] = [20.0, 100.0, 200.0, 100.0];
    const B: [f32; 4] = [300.0, 100.0, 200.0, 100.0];

    #[test]
    fn snaps_to_edges_and_centers() {
        let lx = snap_lines(&[A], 1024.0, 600.0, true);
        // Left edge 3 px off A's left edge.
        assert_eq!(best_line(&[23.0], &lx, 6.0), Some(-3.0));
        // Screen center (512).
        assert_eq!(best_line(&[509.0], &lx, 6.0), Some(3.0));
        // Too far away: no snap.
        assert_eq!(best_line(&[40.0], &lx, 6.0), None);
    }

    #[test]
    fn centers_between_neighbours() {
        // A box of 40 between A (ends at 220) and B (starts at 300): even gaps put it at 240.
        let b = [243.0, 120.0, 40.0, 40.0];
        assert_eq!(best_gap(b, &[A, B], true, 6.0), Some(-3.0));
        let marks = gap_marks([240.0, 120.0, 40.0, 40.0], &[A, B]);
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().all(|m| (m.2 - 20.0).abs() < 0.01));
    }

    #[test]
    fn repeats_existing_gap() {
        // A..B gap is 80; a third card after B should snap 80 px after it (580).
        let c = [584.0, 100.0, 200.0, 100.0];
        assert_eq!(best_gap(c, &[A, B], true, 6.0), Some(-4.0));
    }

    #[test]
    fn guides_follow_alignment() {
        let lx = snap_lines(&[A], 1024.0, 600.0, true);
        let ly = snap_lines(&[A], 1024.0, 600.0, false);
        let g = guides_for([20.0, 300.0, 50.0, 50.0], &lx, &ly);
        assert!(g.iter().any(|g| g.vertical && g.pos == 20.0 && g.from == 100.0 && g.to == 350.0));
    }
}

/// Drives the whole editor in memory with real clicks and drags.
#[cfg(test)]
mod ui_tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    struct Rig {
        ctx: egui::Context,
        ed: Editor,
        time: f64,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.ed.root);
        }
    }

    impl Rig {
        fn new(name: &str) -> Rig {
            let root = std::env::temp_dir().join(format!("monix-test-{}-{name}", std::process::id()));
            let dir = root.join("themes").join("t");
            std::fs::create_dir_all(&dir).unwrap();
            let theme = r##"{ "name": "t", "width": 1000, "height": 600, "pages": [{ "elements": [
                { "type": "rect", "x": 100, "y": 100, "w": 200, "h": 200, "color": "#123456" },
                { "type": "text", "x": 120, "y": 110, "w": 100, "h": 20, "text": "CARD" },
                { "type": "rect", "x": 120, "y": 160, "w": 40, "h": 40, "color": "#FF0000" },
                { "type": "rect", "x": 600, "y": 100, "w": 50, "h": 50 } ] }] }"##;
            std::fs::write(dir.join("theme.json"), theme).unwrap();
            let ctx = egui::Context::default();
            let ed = Editor::create(&ctx, root, Some("t".into()));
            let mut rig = Rig { ctx, ed, time: 0.0 };
            rig.ed.smart = false;
            rig.ed.grid = 0.0;
            for _ in 0..3 {
                rig.frame(vec![]);
            }
            rig
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 880.0))), time: Some(self.time), events, ..Default::default() };
            let ed = &mut self.ed;
            let mut out = self.ctx.run_ui(input, |ui| ed.show(ui));
            out.textures_delta.clear();
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }

        fn at(&self, x: f32, y: f32) -> Pos2 {
            let (o, s) = self.ed.canvas_at;
            Pos2::new(o.x + x * s, o.y + y * s)
        }

        fn click(&mut self, x: f32, y: f32) {
            let p = self.at(x, y);
            self.frame(vec![Event::PointerMoved(p)]);
            self.button(p, true);
            self.button(p, false);
            self.frame(vec![]);
        }

        fn drag(&mut self, a: (f32, f32), b: (f32, f32)) {
            let (p, q) = (self.at(a.0, a.1), self.at(b.0, b.1));
            self.frame(vec![Event::PointerMoved(p)]);
            self.button(p, true);
            for i in 1..=8 {
                self.frame(vec![Event::PointerMoved(p + (q - p) * (i as f32 / 8.0))]);
            }
            self.button(q, false);
            self.frame(vec![]);
        }

        fn wait(&mut self) {
            self.time += 2.0; // so the next click is not a double click
            self.frame(vec![]);
        }

        fn xs(&self) -> Vec<f32> {
            self.ed.theme.pages[0].elements.iter().map(|e| e.x.round()).collect()
        }
    }

    #[test]
    fn locked_group_moves_as_one() {
        let mut t = Rig::new("locked");
        t.ed.group_by_cards();
        t.frame(vec![]);
        assert!(t.ed.theme.pages[0].elements[..3].iter().all(|e| e.group == "CARD" && e.locked));
        // One click takes the whole card; dragging a piece moves all of it.
        t.click(140.0, 180.0);
        assert_eq!(t.ed.sel, vec![0, 1, 2]);
        t.wait();
        t.drag((140.0, 180.0), (190.0, 180.0));
        let xs = t.xs();
        let d = xs[0] - 100.0;
        assert!(d > 30.0, "{xs:?}");
        assert_eq!(xs, vec![100.0 + d, 120.0 + d, 120.0 + d, 600.0]);
        // Double click: only that element, and it still can't leave the formation.
        t.wait();
        t.click(140.0 + d, 180.0);
        t.click(140.0 + d, 180.0);
        assert_eq!(t.ed.sel, vec![2]);
        t.wait();
        t.drag((140.0 + d, 180.0), (100.0 + d, 180.0));
        let xs = t.xs();
        assert_eq!((xs[1] - xs[0], xs[2] - xs[0]), (20.0, 20.0));
        // Unlocked: the piece moves alone.
        for e in &mut t.ed.theme.pages[0].elements {
            e.locked = false;
        }
        t.ed.sel.clear();
        t.wait();
        let x = xs[0] + 40.0;
        t.drag((x, 180.0), (x + 60.0, 180.0));
        let ys = t.xs();
        assert_eq!(&ys[..2], &xs[..2]);
        assert!(ys[2] > xs[2] + 30.0, "{xs:?} {ys:?}");
        // Undo brings it back.
        t.ed.undo();
        assert_eq!(t.xs(), xs);
    }

    #[test]
    fn hidden_views_cannot_be_clicked() {
        let mut t = Rig::new("views");
        t.ed.group_by_cards();
        let (v, new) = groups::add_view(&mut t.ed.theme.pages[0].elements, "CARD", 1).unwrap();
        assert_eq!((v, new.len()), (2, 2));
        for i in groups::members(&t.ed.theme.pages[0].elements, "CARD") {
            t.ed.theme.pages[0].elements[i].locked = false;
        }
        t.frame(vec![]);
        t.click(140.0, 180.0);
        assert_eq!(t.ed.theme.pages[0].elements[t.ed.sel[0]].view, 1);
        t.ed.show_view("CARD", 2);
        t.wait();
        t.click(140.0, 180.0);
        assert_eq!(t.ed.theme.pages[0].elements[t.ed.sel[0]].view, 2);
        // Deleting everything in view 2 leaves a normal card.
        t.ed.sel = new;
        t.ed.delete_selection();
        t.frame(vec![]);
        assert_eq!(config::view_count(&t.ed.theme.pages[0].elements, "CARD"), 0);
    }

    #[test]
    fn hovering_a_layer_highlights_it() {
        let mut t = Rig::new("hover");
        t.ed.group_by_cards();
        t.ed.reveal = Some("CARD".into());
        t.frame(vec![]);
        t.ed.sel.clear();
        t.wait();
        let mut seen: Vec<Vec<usize>> = Vec::new();
        for y in (0..880).step_by(3) {
            t.frame(vec![Event::PointerMoved(Pos2::new(90.0, y as f32))]);
            if !t.ed.hot.is_empty() && seen.last() != Some(&t.ed.hot) {
                seen.push(t.ed.hot.clone());
            }
        }
        // Top-most first: the loose box, the folder and its three pieces.
        assert_eq!(seen, vec![vec![3], vec![0, 1, 2], vec![2], vec![1], vec![0]]);
        // It only highlights: nothing gets selected, and it goes away.
        assert!(t.ed.sel.is_empty());
        let p = t.at(900.0, 500.0);
        t.frame(vec![Event::PointerMoved(p)]);
        assert!(t.ed.hot.is_empty());
    }

    fn on_disk(t: &Rig) -> Config {
        config::load_json(&t.ed.root.join("monix.json")).unwrap()
    }

    fn two_themes(name: &str) -> Rig {
        let mut t = Rig::new(name);
        let dir = t.ed.root.join("themes");
        std::fs::create_dir_all(dir.join("u")).unwrap();
        std::fs::copy(dir.join("t/theme.json"), dir.join("u/theme.json")).unwrap();
        t.ed.themes = list_themes(&t.ed.root);
        t.ed.cfg.panels[0].theme = "t".into();
        t.ed.cfg.panels.push(PanelCfg { theme: "t".into(), ..Default::default() });
        t.wait();
        t
    }

    #[test]
    fn live_changes_reach_the_screen() {
        let mut t = two_themes("live");
        assert_eq!(on_disk(&t).panels.len(), 2);
        // Another theme: its panel shows it, the other one keeps its own.
        t.ed.request_switch("u".into());
        t.frame(vec![]);
        let themes = |c: Config| c.panels.into_iter().map(|p| p.theme).collect::<Vec<_>>();
        assert_eq!(themes(on_disk(&t)), ["u", "t"]);
        assert!(!t.ed.unapplied());
        // Editing the other panel opens its theme and changes nothing.
        t.ed.pick_screen(1);
        t.frame(vec![]);
        assert_eq!(t.ed.theme_name, "t");
        assert_eq!(themes(on_disk(&t)), ["u", "t"]);
        // Edits are written too.
        t.ed.theme.pages[0].elements[0].x = 7.0;
        t.frame(vec![]);
        let saved: Theme = config::load_json(&t.ed.root.join("themes/t/theme.json")).unwrap();
        assert_eq!(saved.pages[0].elements[0].x, 7.0);
    }

    #[test]
    fn without_live_changes_wait_for_apply() {
        let mut t = two_themes("apply");
        t.ed.live = false;
        t.ed.request_switch("u".into());
        t.ed.theme.pages[0].elements[0].x = 7.0;
        t.frame(vec![]);
        assert_eq!(on_disk(&t).panels[0].theme, "t");
        assert!(t.ed.unapplied());
        t.ed.apply();
        assert_eq!(on_disk(&t).panels[0].theme, "u");
        assert!(!t.ed.unapplied());
    }

    #[test]
    fn broken_config_is_never_overwritten() {
        let mut t = two_themes("broken");
        let path = t.ed.root.join("monix.json");
        std::fs::write(&path, "{ broken").unwrap();
        t.ed.cfg_stamp = None;
        t.ed.last_check = Instant::now() - std::time::Duration::from_secs(2);
        t.frame(vec![]);
        t.ed.request_switch("u".into());
        t.frame(vec![]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        assert!(!t.ed.live && t.ed.unapplied());
    }

    #[test]
    fn glass_themes_draw_in_the_editor() {
        let mut t = Rig::new("glass");
        t.ed.add_element("glass", Pos2::new(500.0, 400.0));
        t.ed.add_element("liquid", Pos2::new(500.0, 400.0));
        // The test must not look at the real desktop.
        t.ed.theme.backdrop.clear();
        assert!(t.ed.theme.is_glass());
        t.frame(vec![]);
        t.wait();
        assert!(t.ed.tex.is_some() && t.ed.rendered.is_some());
        t.click(500.0, 400.0);
        assert_eq!(t.ed.sel, vec![5]);
        // Back to plain drawing.
        t.ed.sel = vec![4, 5];
        t.ed.delete_selection();
        t.wait();
        assert!(!t.ed.theme.is_glass() && t.ed.rendered.is_some());
    }
}
