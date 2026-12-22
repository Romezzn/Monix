<p align="center"><img src="docs/logo.svg" width="150" alt="Monix logo"></p>

<h1 align="center">Monix</h1>

<p align="center"><a href="README.md">Español</a> · <b>English</b></p>

A lightweight sensor panel for auxiliary screens: a free and open-source alternative to AIDA64's SensorPanel, written in Rust.

![Default liquidglass theme](themes/default-liquidglass/preview.jpg)

| History | Storage |
|---|---|
| ![History page](docs/history.jpg) | ![Storage page](docs/storage.jpg) |

*Screenshots with sample readings.*

- **Light:** one ~5 MB executable. Classic themes use ~45 MB of private RAM and ~0% CPU, and are only redrawn when values change. The animated liquid glass runs at 60 fps with about 10% of one CPU thread and 110 MB (measured on an i9-14900KF with an RTX 4090).
- **Native:** no .NET, no LibreHardwareMonitor, no other programs running in the background.
- **Any screen:** choose the monitor, size, position and rotation. Run several panels on several screens at once.
- **Game FPS:** measured from the events Windows itself publishes, without injecting anything into the game.
- **Slider pages:** each theme can have several pages that rotate every few seconds, with slide or fade transitions.
- **Visual editor:** drag and drop elements, drop live sensors onto the canvas, and watch your real screen update as you edit.
- **Easy themes:** plain JSON with hot reload. Save the file and the panel updates instantly; if a theme has a mistake, the error is shown on the panel.
- **Your language:** interface, menus and sensor names in English or Spanish.

## Quick start

You need Windows 10 or 11.

1. Download the ZIP of the [latest release](https://github.com/Romezzn/Monix/releases/latest) and unzip the whole folder (`Monix.exe` needs `themes` next to it). You can also [build it](#building).
2. Run `Monix.exe`. It opens on your smallest secondary screen (or a window on the main one).
3. Right-click the panel or the tray icon for the menu (on a touch screen, press and hold).
4. To change pages: tap or click the panel (next page), swipe or drag left/up (next) or right/down (previous), or use the mouse wheel.

On the first run, Monix creates `monix.json` next to the executable.

## Language

Monix follows the Windows display language (English or Spanish). To change it, go to **Screens → Language** in the editor, or set `"language"` in `monix.json` to `auto`, `en` or `es`. The editor, tray menu, error messages, sensor names and text values are translated. Sensor **ids** (`cpu.load`, `vol.c.free`...) never change, so a theme works in any language.

The text you write in a theme is yours and is not translated, but a theme can carry both languages with `{lang:Memory|Memoria}`, as `default-liquidglass` does. `default` (English) and `default-es` (Spanish) are the classic themes.

## Editor

Open it with **Open editor…** in the menu, by running `Monix.exe` a second time, or with `Monix.exe --edit [theme]`.

![Visual editor](docs/editor.png)

- **Live canvas:** drawn by the same engine as the panel, with real sensor values.
- **Elements:** click to select, drag to move, drag the handles to resize (Shift keeps the proportions), Shift+click or drag a box to select several. Arrow keys nudge (Shift = 10 px), Ctrl+D duplicates, Del deletes, and Ctrl+Z / Ctrl+Y undo and redo.
- **Smart guides** (on by default): while you move or resize, elements snap to the edges and centers of other elements and of the screen, pink lines show what is aligned, and spacing snaps to even gaps (with the distance shown). Hold Alt to move freely. Without a match, the grid snap applies.
- **Sensors tab:** search all detected sensors. Drag one onto the canvas to create a text, or onto a bar, graph or gauge to connect it.
- **Groups:** layers live in folders, like in Photoshop. Select elements and press Ctrl+G, or use **By cards** to make a group from each card and its contents. Ctrl+Shift+G ungroups.
  - 🔒 Locked groups move as one piece and keep their layout. A click selects the whole group; double-click an element to edit only that one. Click the padlock to unlock the group and move its elements separately.
  - Drag layers in the list to reorder them or drop them into a folder. Click a folder to select, rename, move, duplicate or delete the whole group.
- **Interactive cards:** select a group and press **+ View** to give the card another view, as many as you want. Each new view starts as a copy of the open one. On the panel, tapping or clicking the card shows its next view; tapping anywhere else changes the page. **Visible in** sets the view of each element ("All views" for the background).
- **Collapsible sections:** fold Pages, Layers and Theme settings to keep the left column short.
- **Pages and Overlay:** add, reorder and duplicate pages. Overlay elements appear on every page.
- **Screens tab:** choose which theme each screen shows, plus rotation, area, always-on-top, automatic or manual page change, and the language.
- **Live mode** (on by default): every change is saved and your screens update at once, also when you choose another theme. Turn it off and nothing changes on screen until you click **Apply changes** (Ctrl+S).
- **New and Duplicate:** start a theme from scratch, using your screen's resolution, or from a copy of another theme.

The editor runs as a separate process, so it uses memory only while it is open.

## Folder layout

```
Monix.exe
monix.json            panels: which theme on which screen
themes/<name>/        theme.json + images (.png/.jpg) + fonts (.ttf/.otf)
src/                  source code
```

## monix.json

```json
{
  "update_ms": 1000,
  "renderer": "software",
  "language": "auto",
  "panels": [
    { "theme": "default-liquidglass", "monitor": "auto", "rotation": 0, "fit": "contain", "topmost": false, "page_change": "auto" }
  ]
}
```

| Key | Meaning |
|---|---|
| `update_ms` | Sensor refresh interval, in milliseconds |
| `renderer` | `software` (lowest memory) or `gpu` |
| `language` | `auto` (Windows language), `en` or `es` |
| `monitor` | `auto` (smallest secondary screen), `primary`, a number (`2` = DISPLAY2), a resolution (`1024x600`) or part of the monitor's name |
| `x`, `y`, `width`, `height` | Optional area inside that monitor (default: the whole screen) |
| `rotation` | `0`, `90`, `180` or `270`, for screens mounted sideways |
| `fit` | `contain` keeps the theme's proportions; `stretch` fills the screen |
| `topmost` | Keep the panel above other windows |
| `page_change` | `auto`: pages rotate by themselves like a slider. `manual`: the page stays until you tap, swipe, click or scroll |
| `enabled` | `false` hides a panel without deleting it |

To list your screens, run `Monix.exe --monitors`.

## Sensors

`Monix.exe --sensors` (or **List sensors** in the menu) lists every sensor detected on your PC with its id and current value.

| Group | Examples |
|---|---|
| CPU | `cpu.load`, `cpu.load.3`, `cpu.load.max`, `cpu.clock`, `cpu.clock.max`, `cpu.name` |
| CPU (PawnIO) | `cpu.temp`, `cpu.temp.max`, `cpu.temp.avg`, `cpu.temp.core0`, `cpu.temp.ccd0` (AMD), `cpu.power`, `cpu.power.cores`, `cpu.voltage` |
| Motherboard (PawnIO) | `mb.temp.system`, `mb.temp.cpu`, `mb.fan.cpu`, `mb.fan.sys`, `mb.fan.aux0`, `mb.volt.vcore`, `mb.volt.3vsb`, `mb.volt.vbat`, `mb.chip`, `mb.name` |
| Memory | `mem.used`, `mem.total`, `mem.load`, `mem.commit.used`, `mem.pagefile.usage` |
| GPU (any vendor) | `gpu0.name`, `gpu0.load`, `gpu0.load.3d`, `gpu0.load.encode`, `gpu0.vram.used`, `gpu0.vram.load` |
| Game in front (administrator) | `fps`, `fps.app`; they only exist while a game is drawing |
| GPU (NVIDIA) | `gpu0.temp`, `gpu0.clock.core`, `gpu0.clock.mem`, `gpu0.power`, `gpu0.fan`, `gpu0.pstate` |
| Volumes | `vol.c.free`, `vol.c.total`, `vol.c.usage`, `vol.c.label`, `vol.c.read`, `vol.c.write` |
| Disks | `disk0.model`, `disk0.temp`, `disk0.health`, `disk0.status`, `disk0.power_on`, `disk0.data_written`, `disk0.activity` |
| Network | `net.main.down`, `net.main.up`, `net.total.down`, `net.<adapter>.down` |
| System | `sys.uptime`, `sys.processes`, `sys.threads`, `battery.level` |
| Time | `{time:HH:mm:ss}`, `{date:dddd, d MMMM}` (in your system's language) |

Notes:

- Health data for SATA drives (SMART) requires running Monix as administrator. For NVMe drives it usually works without.
- CPU temperatures and motherboard sensors need the free, signed [PawnIO](https://pawnio.eu) driver (`winget install namazso.PawnIO`) and Monix running as administrator: right-click the panel and choose **Restart as administrator**. When Monix runs elevated, **Start with Windows** creates a logon task, so it starts elevated without a UAC prompt, also when you open `Monix.exe` by hand. Windows doesn't expose these sensors to normal programs, which is why a driver is needed.
- Monix only *reads* hardware registers. It never changes fan speeds, clocks or voltages.
- Motherboard support: Nuvoton NCT6791D–NCT6799D chips (most ASUS, ASRock and MSI boards). ITE chips (Gigabyte) are detected but not read yet. Voltage names are the chip's inputs; some boards add their own dividers.
- CPU support: Intel (per-core, package, VID, RAPL power) and AMD Zen 1–5 (Tctl, CCDs, package power). The AMD code has not been tested on real hardware yet.

### Included themes

![The 16 themes](themes/galeria.jpg)

`default-liquidglass` is the default theme: liquid glass over your live wallpaper, Wallpaper Engine included (details in [THEMES.md](THEMES.md)).

Besides `default` and `default-es` there are 16 themes with Spanish text, at 1024×600: `sistema-solar` (Solar system), `agujero-negro` (Black hole), `puente-de-mando` (Ship bridge), `carta-celeste` (Star chart), `ciudad-de-hilos` (City of threads), `magma` (Magma), `reactor` (Reactor), `neon-84` (Neon 84), `terminal` (Terminal), `plano-tecnico` (Blueprint), `carreras` (Racing), `alta-fidelidad` (Hi-fi), `montana` (Mountains), `suizo` (Swiss), `metro` (Metro map), `periodico` (Newspaper).

- Where you see small dots next to the drive (or the planets), tap that area to switch drive or reading.
- They are generated by `mockups/arte`: `escenas.py` draws the backgrounds, `construir.mjs` places the data and `montar_temas.py` puts it together. Use the editor for small changes; generating a theme again overwrites manual edits.
- `neon-84` includes the Orbitron font ([SIL Open Font License 1.1](themes/neon-84/OFL.txt)).

## Making themes

See [THEMES.md](THEMES.md). In short:

```json
{
  "width": 1024, "height": 600, "background": "#0A0E13",
  "pages": [
    { "name": "CPU", "elements": [
      { "type": "text",  "x": 40, "y": 40, "text": "CPU {cpu.load}", "size": 40, "weight": "bold" },
      { "type": "gauge", "x": 40, "y": 120, "w": 200, "h": 200, "sensor": "cpu.load", "color": "#00D1FF" },
      { "type": "graph", "x": 280, "y": 120, "w": 400, "h": 120, "sensor": "cpu.load", "max": 100 }
    ]}
  ]
}
```

To preview a theme without a screen, render it to an image: `Monix.exe --snapshot default preview.png [page]`.

## Building

You need [Rust](https://rustup.rs) and the MSVC build tools.

```powershell
git clone https://github.com/Romezzn/Monix.git
cd Monix\src
.\build.ps1        # builds in release mode and copies Monix.exe to the root folder
.\release.ps1      # makes the ZIP for a release
```

### Adding a language

All translations live in `src/i18n.rs`: one table per language, keyed by the English text. To add one, copy the `SPANISH` table, translate it, add the language to `Lang` and `LANGUAGES`, and send a pull request.

## Roadmap

- [x] Panel engine: multiple screens, rotation, pages with transitions, hot reload
- [x] Sensors: CPU, memory, GPU, NVIDIA, volumes, disks and SMART, network, system
- [x] Visual editor (drag and drop, live sensor browser, screens setup)
- [x] PawnIO: CPU temperatures (Intel/AMD), motherboard fans, voltages and temperatures (Nuvoton Super I/O)
- [x] Liquid glass over the live wallpaper, and game FPS
- [x] Full Spanish translation (editor, menus, sensor names, docs), with a language setting
- [ ] ITE Super I/O chips (Gigabyte), fan duty %
- [ ] AMD and Intel GPU temperatures

## License

MIT. Themes in `themes/` are shared under the license chosen by their authors (default: MIT).

The PawnIO modules embedded from `src/pawnio/` (IntelMSR, AMDFamily17, LpcIO) are unmodified binaries from [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules), licensed LGPL-2.1. See `src/pawnio/COPYING`.

