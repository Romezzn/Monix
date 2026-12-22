# Monix theme format

**English** · [Español](THEMES.es.md)

A theme is a folder inside `themes/` that contains a `theme.json`, plus any images (`.png`, `.jpg`) and fonts (`.ttf`, `.otf`) it uses. Monix watches the folder and reloads the theme every time a file in it changes.

If the JSON has a mistake, a red banner on the panel shows the line and column, and the last working version stays on screen.

## Theme

```json
{
  "name": "My theme",
  "author": "you",
  "width": 1024,
  "height": 600,
  "background": "#000000",
  "background_image": "bg.png",
  "font": "Segoe UI",
  "color": "#FFFFFF",
  "page_duration": 10,
  "transition": "slide",
  "transition_ms": 450,
  "overlay": [],
  "pages": []
}
```

| Key | Meaning |
|---|---|
| `width`, `height` | The design size. The panel scales it to the real screen. |
| `background`, `background_image` | The default background for every page. |
| `font`, `color` | Defaults for text elements. A font file placed in the theme folder can be used by its family name. |
| `page_duration` | Seconds each page stays on screen. |
| `transition` | `slide`, `fade` or `none`. |
| `overlay` | Elements drawn on top of every page, such as a clock, a header or page dots. |
| `pages` | `[{ "name", "duration", "background", "background_image", "elements": [...] }]` |
| `elements` | A shortcut for single-page themes: use it instead of `pages`. |

## Elements

Every element has `type`, `x`, `y`, `w`, `h` and `opacity`. Elements are drawn in order, so later ones appear on top.

### Groups and interactive cards

```json
{ "type": "rect", "x": 690, "y": 340, "w": 310, "h": 212, "group": "Drives", "locked": true },
{ "type": "text", "x": 710, "y": 356, "text": "{vol.c.free}", "group": "Drives", "locked": true, "view": 1 },
{ "type": "text", "x": 710, "y": 356, "text": "{vol.d.free}", "group": "Drives", "locked": true, "view": 2 }
```

- **Group:** elements with the same `group` on a page form a card (a folder in the editor). Keep them next to each other in the file: the editor gathers them.
- **Locked:** the editor moves the whole group as one piece. It has no effect on the panel.
- **View:** `view` 1, 2, 3... shows the element only in that view of the card; without it, the element is always visible. A card with two or more views is interactive: tapping it shows the next one.
- **Dots:** a `pages` element inside an interactive card shows the card's views instead of the pages.

### text

```json
{ "type": "text", "x": 20, "y": 20, "text": "GPU {gpu0.temp} · {gpu0.power}", "size": 24,
  "font": "Segoe UI", "weight": "bold", "italic": false, "color": "#FFFFFF",
  "align": "left", "valign": "top", "shadow": "#00000080",
  "sensor": "gpu0.temp", "thresholds": [{ "value": 80, "color": "#FF4D5E" }] }
```

- **Width:** with `w` = 0, `x` is the anchor point: the left edge, the center or the right edge, depending on `align`. With `w` > 0, the text wraps inside the box.
- **Narrow fonts:** put the width in the name, for example `Bahnschrift Condensed`.
- **Weight:** `thin`, `light`, `normal`, `medium`, `semibold`, `bold`, `black`, or a number from 100 to 900.

### bar

```json
{ "type": "bar", "x": 20, "y": 80, "w": 300, "h": 16, "sensor": "mem.load", "min": 0, "max": 100,
  "direction": "right", "radius": 8, "color": "#00D1FF", "background": "#FFFFFF20",
  "segments": 20, "gap": 3, "gradient": ["#3DDC97", "#FFB547", "#FF4D5E"], "stroke": "#FFFFFF40" }
```

- **Direction:** `right`, `left`, `up` or `down`.
- **Segments:** `segments` > 0 draws LED-style blocks.
- **Gradient:** `gradient` spreads its colors along the bar.

### graph

```json
{ "type": "graph", "x": 20, "y": 120, "w": 400, "h": 100, "sensor": "net.main.down",
  "samples": 120, "color": "#00D1FF", "fill": "#00D1FF30", "thickness": 2, "grid": "#FFFFFF10",
  "background": "#FFFFFF08", "radius": 8 }
```

Monix keeps the last 600 samples of every sensor. Without `max`, the scale adapts to the highest value currently visible.

### gauge

```json
{ "type": "gauge", "x": 20, "y": 240, "w": 200, "h": 200, "sensor": "cpu.load",
  "start_angle": -135, "sweep": 270, "thickness": 16, "color": "#00D1FF", "background": "#FFFFFF14",
  "needle": "#FFFFFF", "image": "needle.png" }
```

- **Angles:** in degrees, where 0 is the top and positive goes clockwise. A `sweep` of 360 draws a full ring.
- **Segments:** `segments` > 0 splits the arc into blocks separated by `gap`; `gradient` colors them. `"flat": true` gives a plain arc straight ends.
- **Needle image:** `image` should point straight up. It rotates around the center of the element.

### image, rect, ellipse, line

```json
{ "type": "image",   "x": 0, "y": 0, "w": 64, "h": 64, "image": "logo.png" }
{ "type": "rect",    "x": 10, "y": 10, "w": 300, "h": 200, "color": "#121922", "radius": 14, "stroke": "#FFFFFF20" }
{ "type": "ellipse", "x": 10, "y": 10, "w": 20, "h": 20, "color": "#3DDC97", "sensor": "cpu.load",
  "thresholds": [{ "value": 80, "color": "#FF4D5E" }] }
{ "type": "line",    "x": 10, "y": 60, "w": 500, "h": 0, "thickness": 1, "color": "#FFFFFF20" }
```

### Moving elements

Any element with a `sensor` can travel: it moves `move_x` and `move_y` pixels as the sensor goes from `min` to `max`.

```json
{ "type": "image", "x": 300, "y": 300, "w": 14, "h": 20, "image": "arrow.png", "sensor": "mem.load", "move_y": -220 }
```

### pages

Page indicator dots, centered inside `w`:

```json
{ "type": "pages", "x": 0, "y": 570, "w": 1024, "h": 8, "color": "#00D1FF", "background": "#FFFFFF30" }
```

## Text templates

| Template | Result |
|---|---|
| `{cpu.load}` | `37%`: the value with an automatic unit |
| `{vol.c.free}` | `416 GB`: bytes are scaled automatically |
| `{vol.c.free:G}` | Always shown in GB (`K`, `M`, `G` or `T`) |
| `{cpu.clock:.1}` | `5416.0 MHz`: a fixed number of decimals |
| `{mem.used:G,.1,nounit}` | `15.8`: the number only |
| `{gpu0.temp:unit}` | `°C`: the unit only |
| `{gpu0.name:short}` | `RTX 4090`: the name without the brand |
| `{cpu.load:raw}` | `37.42`: the raw value |
| `{disk0.temp:name}` | The sensor's description, in Monix's language |
| `{time:HH:mm:ss}` | The time ([Windows time format](https://learn.microsoft.com/windows/win32/intl/hour--minute--and-second-format-pictures)) |
| `{date:dddd, d MMMM yyyy}` | The date in the system language ([Windows date format](https://learn.microsoft.com/windows/win32/intl/day--month--year--and-era-format-pictures)) |
| `{{` | A literal `{` |

A sensor that doesn't exist on the PC shows `--`, so a theme still works on machines with fewer drives or another GPU.

## Colors

`#RGB`, `#RRGGBB`, `#RRGGBBAA` (the last pair is the alpha), `rgb(0,209,255)`, `rgba(0,209,255,0.5)` or `transparent`.

## Thresholds

`thresholds` changes the color when the element's `sensor` value reaches a limit. The highest threshold reached wins:

```json
"thresholds": [{ "value": 70, "color": "#FFB547" }, { "value": 90, "color": "#FF4D5E" }]
```

## Sharing

Put the theme folder (with a `preview.png` made by `Monix.exe --snapshot <theme> themes/<theme>/preview.png`) in a zip or a pull request.

## Liquid glass

With `"backdrop": "wallpaper"` in the theme, Monix uses the graphics card to draw glass that bends and blurs your live wallpaper. When the page changes, the old cards fade before the new ones appear, and the ones that match stay in place; taps make ripples. Between cards the wallpaper shows untouched.

- `"type": "glass"`: a piece of glass. `radius`, `blur` (pixels, 7), `refraction` (how much the edges bend, 1) and `color` (tint; its alpha sets the strength).
- `"type": "liquid"`: a vessel that fills up with `sensor` (`min`, `max`). `direction`: `up` or `right`; `gradient`: bottom and surface colors; `thresholds` works as in bars.
- In the theme: `flow` (strength of the currents, 1; 0 = still) and `fps` (30, from 5 to 60; higher is smoother and uses more CPU). Graphs and liquids glide between readings.
- `number_seconds` (2): how often written numbers change. They show the average of that time and stay put in between; 0 follows every reading. For clocks, `{cpu.clock:G}` writes "5.3 GHz".

Text and graphs always sit above the glass. A page holds up to 24 glasses and 32 liquids.

**Which wallpaper shows:** the one behind the panel. If Wallpaper Engine only runs on another screen, a part of that one is used, chosen so that no icons are in it. If the wallpaper can't be read, `background_image` is used. When Wallpaper Engine pauses (with a maximized window, for example) the picture stops, but the currents keep it moving inside the glass.
