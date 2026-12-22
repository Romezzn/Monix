//! `monix.json` (which panels to show, where) and `themes/<name>/theme.json`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Sensor polling interval in milliseconds.
    pub update_ms: u64,
    /// "software" (lowest memory, default) or "gpu".
    pub renderer: String,
    /// Interface language: "auto" (Windows language), "en" or "es".
    pub language: String,
    pub panels: Vec<PanelCfg>,
}

impl Default for Config {
    fn default() -> Self {
        Config { update_ms: 1000, renderer: "software".into(), language: "auto".into(), panels: vec![PanelCfg::default()] }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PanelCfg {
    pub enabled: bool,
    /// Folder name inside `themes/`.
    pub theme: String,
    /// "auto" (smallest secondary screen), "primary", a number (1 = DISPLAY1),
    /// a resolution ("1024x600") or part of the monitor name.
    pub monitor: String,
    /// Optional position/size inside that monitor. Default: the whole monitor.
    pub x: i32,
    pub y: i32,
    pub width: Option<i32>,
    pub height: Option<i32>,
    /// 0, 90, 180 or 270 degrees (for screens mounted sideways).
    pub rotation: u32,
    /// "stretch" fills the window, "contain" keeps the theme's aspect ratio.
    pub fit: String,
    pub topmost: bool,
    /// "auto": pages rotate by themselves (slider). "manual": the page only
    /// changes when you tap, swipe, click or use the mouse wheel.
    pub page_change: String,
}

impl Default for PanelCfg {
    fn default() -> Self {
        PanelCfg {
            enabled: true,
            theme: "default-liquidglass".into(),
            monitor: "auto".into(),
            x: 0,
            y: 0,
            width: None,
            height: None,
            rotation: 0,
            fit: "contain".into(),
            topmost: false,
            page_change: "auto".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub author: String,
    /// Design size in pixels. The panel is scaled to the real window.
    pub width: f32,
    pub height: f32,
    pub background: String,
    pub background_image: String,
    /// "wallpaper": liquid glass over the live desktop wallpaper.
    pub backdrop: String,
    /// Liquid glass: strength of the currents and frames per second.
    pub flow: f32,
    pub fps: u32,
    /// Liquid glass: seconds each written number stays before it changes.
    pub number_seconds: f32,
    /// Defaults for text elements.
    pub font: String,
    pub color: String,
    /// Seconds each page is shown (when there are several pages).
    pub page_duration: f32,
    /// "slide", "fade" or "none".
    pub transition: String,
    pub transition_ms: u32,
    /// Elements drawn above every page (clock, title bar...).
    pub overlay: Vec<Element>,
    pub pages: Vec<Page>,
    /// Shortcut for single-page themes.
    pub elements: Vec<Element>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            name: String::new(),
            author: String::new(),
            width: 1024.0,
            height: 600.0,
            background: "#000000".into(),
            background_image: String::new(),
            backdrop: String::new(),
            flow: 1.0,
            fps: 30,
            number_seconds: 2.0,
            font: "Segoe UI".into(),
            color: "#FFFFFF".into(),
            page_duration: 10.0,
            transition: "slide".into(),
            transition_ms: 450,
            overlay: Vec::new(),
            pages: Vec::new(),
            elements: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Page {
    pub name: String,
    pub duration: Option<f32>,
    pub background: Option<String>,
    pub background_image: Option<String>,
    pub elements: Vec<Element>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Threshold {
    /// The color applies when the value is >= this.
    pub value: f64,
    pub color: String,
}

/// One drawable item. Which fields matter depends on `type`:
/// text, bar, graph, gauge, image, rect, ellipse, line.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Element {
    #[serde(rename = "type")]
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Text template: "CPU {cpu.temp}", "{time:HH:mm}", "{vol.c.free:G,.1}".
    pub text: String,
    /// Sensor driving bars, graphs, gauges and thresholds.
    pub sensor: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub color: Option<String>,
    pub background: Option<String>,
    pub stroke: Option<String>,
    pub stroke_width: f32,
    pub font: Option<String>,
    pub size: f32,
    /// "normal", "bold", "light", "black" or 100..900.
    pub weight: serde_json::Value,
    pub italic: bool,
    /// left, center, right
    pub align: String,
    /// top, middle, bottom
    pub valign: String,
    pub radius: f32,
    pub thickness: f32,
    /// Glass: how much it blurs (pixels) and bends what is behind.
    pub blur: f32,
    pub refraction: f32,
    /// Gauge: degrees, 0 = top, clockwise.
    pub start_angle: f32,
    pub sweep: f32,
    /// Gauge: straight ends instead of round ones.
    pub flat: bool,
    /// Pixels the element travels as its sensor goes from min to max.
    pub move_x: f32,
    pub move_y: f32,
    /// Bar fill direction: right, left, up, down.
    pub direction: String,
    /// Bar and gauge: number of LED-style segments (0 = solid).
    pub segments: u32,
    pub gap: f32,
    /// Bar: colors spread along the bar.
    pub gradient: Vec<String>,
    /// Graph: number of samples shown; fill color under the line.
    pub samples: u32,
    pub fill: Option<String>,
    pub grid: Option<String>,
    /// Gauge: needle color.
    pub needle: Option<String>,
    /// Image file (inside the theme folder). For gauges: a needle image that
    /// points up and rotates around the element's center.
    pub image: String,
    pub opacity: f32,
    pub thresholds: Vec<Threshold>,
    pub shadow: Option<String>,
    /// Card this element belongs to: a folder in the editor's layer list.
    pub group: String,
    /// View of the card that shows this element: 1, 2, 3... (0 = all of them).
    /// Tapping a card with several views shows the next one.
    pub view: u32,
    /// Editor only: the group moves as one piece (same value in all of it).
    pub locked: bool,
}

impl Element {
    /// Shapes that usually hold a card's contents.
    pub fn is_card(&self) -> bool {
        matches!(self.kind.as_str(), "rect" | "glass")
    }
}

impl Default for Element {
    fn default() -> Self {
        Element {
            kind: "text".into(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            text: String::new(),
            sensor: String::new(),
            min: None,
            max: None,
            color: None,
            background: None,
            stroke: None,
            stroke_width: 1.0,
            font: None,
            size: 20.0,
            weight: serde_json::Value::Null,
            italic: false,
            align: "left".into(),
            valign: "top".into(),
            radius: 0.0,
            thickness: 12.0,
            blur: 7.0,
            refraction: 1.0,
            start_angle: -135.0,
            sweep: 270.0,
            flat: false,
            move_x: 0.0,
            move_y: 0.0,
            direction: "right".into(),
            segments: 0,
            gap: 2.0,
            gradient: Vec::new(),
            samples: 60,
            fill: None,
            grid: None,
            needle: None,
            image: String::new(),
            opacity: 1.0,
            thresholds: Vec::new(),
            shadow: None,
            group: String::new(),
            view: 0,
            locked: false,
        }
    }
}

/// Which view each card shows: page (or `OVERLAY`) -> group -> view.
/// A card that is not listed shows its first view.
pub type Views = std::collections::HashMap<usize, std::collections::HashMap<String, u32>>;
pub const OVERLAY: usize = usize::MAX;

/// How many views a card has; 0 or 1 means there is nothing to switch.
pub fn view_count(list: &[Element], group: &str) -> u32 {
    list.iter().filter(|e| !group.is_empty() && e.group == group).map(|e| e.view).max().unwrap_or(0)
}

pub fn current_view(views: &Views, page: usize, group: &str) -> u32 {
    views.get(&page).and_then(|m| m.get(group)).copied().unwrap_or(1)
}

/// Forgets views that no longer exist, so those cards show their first one.
pub fn prune_views(views: &mut Views, overlay: &[Element], pages: &[Page]) {
    views.retain(|&page, cards| {
        let list = if page == OVERLAY { Some(overlay) } else { pages.get(page).map(|p| p.elements.as_slice()) };
        cards.retain(|name, v| list.is_some_and(|l| *v <= view_count(l, name)));
        !cards.is_empty()
    });
}

/// Is the element visible with the cards' current views?
pub fn shown(e: &Element, page: usize, views: &Views) -> bool {
    e.view == 0 || e.group.is_empty() || e.view == current_view(views, page, &e.group)
}

impl Theme {
    /// Drawn by the liquid glass engine instead of plain Direct2D.
    pub fn is_glass(&self) -> bool {
        let glass = |l: &[Element]| l.iter().any(|e| matches!(e.kind.as_str(), "glass" | "liquid"));
        !self.backdrop.is_empty() || glass(&self.overlay) || glass(&self.elements) || self.pages.iter().any(|p| glass(&p.elements))
    }

    /// Pages to show; a theme with only `elements` has one page.
    pub fn page_list(&self) -> Vec<Page> {
        if self.pages.is_empty() {
            vec![Page { elements: self.elements.clone(), ..Default::default() }]
        } else {
            self.pages.clone()
        }
    }
}

/// Theme JSON without the fields that equal their defaults, so saved
/// themes stay short and readable.
pub fn theme_to_json(t: &Theme) -> String {
    use serde_json::{to_value, Value};
    fn strip(v: Value, d: &Value, keep: &[&str]) -> Value {
        match (v, d) {
            (Value::Object(mut m), Value::Object(dm)) => {
                m.retain(|k, val| keep.contains(&k.as_str()) || dm.get(k) != Some(val));
                Value::Object(m)
            }
            (v, _) => v,
        }
    }
    let del = to_value(Element::default()).unwrap();
    let dpage = to_value(Page::default()).unwrap();
    let els = |list: &[Element]| -> Value { Value::Array(list.iter().map(|e| strip(to_value(e).unwrap(), &del, &["type", "x", "y"])).collect()) };
    let mut v = strip(to_value(t).unwrap(), &to_value(Theme::default()).unwrap(), &["name", "width", "height"]);
    if let Value::Object(m) = &mut v {
        if !t.overlay.is_empty() {
            m.insert("overlay".into(), els(&t.overlay));
        }
        if !t.elements.is_empty() {
            m.insert("elements".into(), els(&t.elements));
        }
        if !t.pages.is_empty() {
            let pages = t
                .pages
                .iter()
                .map(|p| {
                    let mut pv = strip(to_value(p).unwrap(), &dpage, &["name"]);
                    if let Value::Object(pm) = &mut pv {
                        pm.insert("elements".into(), els(&p.elements));
                    }
                    pv
                })
                .collect();
            m.insert("pages".into(), Value::Array(pages));
        }
    }
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

pub fn load_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Folder that holds `monix.json` and `themes/`: next to the exe, or the
/// nearest parent that has a `themes` folder (handy while developing).
pub fn root_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let start = dir.clone();
    for _ in 0..5 {
        if dir.join("themes").is_dir() {
            return dir;
        }
        match dir.parent() {
            Some(p) => dir = p.to_path_buf(),
            None => break,
        }
    }
    start
}

pub fn mtime(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Newest modification time of a theme folder (json, images, fonts).
pub fn dir_mtime(dir: &Path) -> Option<std::time::SystemTime> {
    let mut best = mtime(dir);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Some(t) = mtime(&e.path()) {
                best = Some(best.map_or(t, |b| b.max(t)));
            }
        }
    }
    best
}

/// Parses "#RGB", "#RRGGBB", "#RRGGBBAA", "rgba(r,g,b,a)" or "transparent".
pub fn parse_color(s: &str) -> Option<[f32; 4]> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("transparent") || s.eq_ignore_ascii_case("none") {
        return Some([0.0; 4]);
    }
    if let Some(h) = s.strip_prefix('#') {
        let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        let (r, g, b, a) = match h.len() {
            3 => (v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17, 255),
            6 => (v(0, 2)?, v(2, 2)?, v(4, 2)?, 255),
            8 => (v(0, 2)?, v(2, 2)?, v(4, 2)?, v(6, 2)?),
            _ => return None,
        };
        return Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]);
    }
    let inner = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb("))?.strip_suffix(')')?;
    let p: Vec<f32> = inner.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    match p.len() {
        3 => Some([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0, 1.0]),
        4 => Some([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0, if p[3] > 1.0 { p[3] / 255.0 } else { p[3] }]),
        _ => None,
    }
}
