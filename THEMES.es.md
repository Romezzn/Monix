# Formato de los temas de Monix

[English](THEMES.md) · **Español**

Un tema es una carpeta dentro de `themes/` que contiene un `theme.json` y las imágenes (`.png`, `.jpg`) y fuentes (`.ttf`, `.otf`) que use. Monix vigila la carpeta y recarga el tema cada vez que cambia uno de sus archivos.

Si el JSON tiene un error, una franja roja en el panel indica la línea y la columna, y la última versión que funcionaba sigue en pantalla.

Las claves del JSON (`type`, `width`, `color`…) y sus valores (`slide`, `bold`…) van siempre en inglés, sea cual sea el idioma de Monix. Los textos que escribes en `text` y `name` pueden estar en cualquier idioma.

## Tema

```json
{
  "name": "Mi tema",
  "author": "tú",
  "width": 1024,
  "height": 600,
  "background": "#000000",
  "background_image": "fondo.png",
  "font": "Segoe UI",
  "color": "#FFFFFF",
  "page_duration": 10,
  "transition": "slide",
  "transition_ms": 450,
  "overlay": [],
  "pages": []
}
```

| Clave | Significado |
|---|---|
| `width`, `height` | El tamaño de diseño. El panel lo escala a la pantalla real. |
| `background`, `background_image` | El fondo por defecto de todas las páginas. |
| `font`, `color` | Valores por defecto de los textos. Una fuente guardada en la carpeta del tema se puede usar por su nombre de familia. |
| `page_duration` | Segundos que cada página se queda en pantalla. |
| `transition` | `slide` (deslizar), `fade` (fundido) o `none` (ninguna). |
| `overlay` | La capa fija: elementos que se dibujan encima de todas las páginas, como un reloj, una cabecera o los puntos de página. |
| `pages` | `[{ "name", "duration", "background", "background_image", "elements": [...] }]` |
| `elements` | Atajo para temas de una sola página: úsalo en lugar de `pages`. |

## Elementos

Todos los elementos tienen `type`, `x`, `y`, `w`, `h` y `opacity`. Se dibujan en orden, así que los últimos quedan encima.

### Grupos y tarjetas interactivas

```json
{ "type": "rect", "x": 690, "y": 340, "w": 310, "h": 212, "group": "Unidades", "locked": true },
{ "type": "text", "x": 710, "y": 356, "text": "{vol.c.free}", "group": "Unidades", "locked": true, "view": 1 },
{ "type": "text", "x": 710, "y": 356, "text": "{vol.d.free}", "group": "Unidades", "locked": true, "view": 2 }
```

- **Grupo:** los elementos con el mismo `group` en una página forman una tarjeta (una carpeta en el editor). Ponlos seguidos en el archivo: el editor los junta.
- **Bloqueo:** con `locked`, el editor mueve todo el grupo como una sola pieza. No afecta al panel.
- **Vista:** `view` 1, 2, 3... muestra el elemento solo en esa vista de la tarjeta; si no se indica, se ve siempre. Una tarjeta con dos o más vistas es interactiva: al tocarla se muestra la siguiente.
- **Puntos:** un elemento `pages` dentro de una tarjeta interactiva indica sus vistas, no las páginas.

### text (texto)

```json
{ "type": "text", "x": 20, "y": 20, "text": "GPU {gpu0.temp} · {gpu0.power}", "size": 24,
  "font": "Segoe UI", "weight": "bold", "italic": false, "color": "#FFFFFF",
  "align": "left", "valign": "top", "shadow": "#00000080",
  "sensor": "gpu0.temp", "thresholds": [{ "value": 80, "color": "#FF4D5E" }] }
```

- **Ancho:** con `w` = 0, `x` es el punto de anclaje: el borde izquierdo, el centro o el borde derecho, según `align` (`left`, `center`, `right`). Con `w` > 0, el texto se ajusta dentro de la caja.
- **Fuentes estrechas:** escribe el ancho en el nombre, por ejemplo `Bahnschrift Condensed`.
- **Peso:** `thin`, `light`, `normal`, `medium`, `semibold`, `bold`, `black`, o un número de 100 a 900.

### bar (barra)

```json
{ "type": "bar", "x": 20, "y": 80, "w": 300, "h": 16, "sensor": "mem.load", "min": 0, "max": 100,
  "direction": "right", "radius": 8, "color": "#00D1FF", "background": "#FFFFFF20",
  "segments": 20, "gap": 3, "gradient": ["#3DDC97", "#FFB547", "#FF4D5E"], "stroke": "#FFFFFF40" }
```

- **Dirección:** `right` (derecha), `left` (izquierda), `up` (arriba) o `down` (abajo).
- **Segmentos:** con `segments` > 0 se dibujan bloques tipo LED.
- **Degradado:** `gradient` reparte sus colores a lo largo de la barra.

### graph (gráfica)

```json
{ "type": "graph", "x": 20, "y": 120, "w": 400, "h": 100, "sensor": "net.main.down",
  "samples": 120, "color": "#00D1FF", "fill": "#00D1FF30", "thickness": 2, "grid": "#FFFFFF10",
  "background": "#FFFFFF08", "radius": 8 }
```

Monix guarda las últimas 600 muestras de cada sensor. Sin `max`, la escala se adapta al valor más alto que se ve en ese momento.

### gauge (indicador)

```json
{ "type": "gauge", "x": 20, "y": 240, "w": 200, "h": 200, "sensor": "cpu.load",
  "start_angle": -135, "sweep": 270, "thickness": 16, "color": "#00D1FF", "background": "#FFFFFF14",
  "needle": "#FFFFFF", "image": "aguja.png" }
```

- **Ángulos:** en grados; 0 es arriba y los positivos van en el sentido de las agujas del reloj. Un `sweep` de 360 dibuja un anillo completo.
- **Segmentos:** con `segments` > 0 el arco se parte en bloques separados por `gap`; `gradient` les da color. `"flat": true` deja rectos los extremos de un arco normal.
- **Imagen de aguja:** la imagen de `image` debe apuntar hacia arriba. Gira alrededor del centro del elemento.

### image, rect, ellipse, line (imagen, caja, elipse, línea)

```json
{ "type": "image",   "x": 0, "y": 0, "w": 64, "h": 64, "image": "logo.png" }
{ "type": "rect",    "x": 10, "y": 10, "w": 300, "h": 200, "color": "#121922", "radius": 14, "stroke": "#FFFFFF20" }
{ "type": "ellipse", "x": 10, "y": 10, "w": 20, "h": 20, "color": "#3DDC97", "sensor": "cpu.load",
  "thresholds": [{ "value": 80, "color": "#FF4D5E" }] }
{ "type": "line",    "x": 10, "y": 60, "w": 500, "h": 0, "thickness": 1, "color": "#FFFFFF20" }
```

### Elementos que se mueven

Cualquier elemento con `sensor` puede desplazarse: recorre `move_x` y `move_y` píxeles cuando el sensor va de `min` a `max`.

```json
{ "type": "image", "x": 300, "y": 300, "w": 14, "h": 20, "image": "flecha.png", "sensor": "mem.load", "move_y": -220 }
```

### pages (puntos de página)

Puntos que indican la página actual, centrados dentro de `w`:

```json
{ "type": "pages", "x": 0, "y": 570, "w": 1024, "h": 8, "color": "#00D1FF", "background": "#FFFFFF30" }
```

## Plantillas de texto

| Plantilla | Resultado |
|---|---|
| `{cpu.load}` | `37%`: el valor con su unidad automática |
| `{vol.c.free}` | `416 GB`: los bytes se escalan solos |
| `{vol.c.free:G}` | Siempre en GB (`K`, `M`, `G` o `T`) |
| `{cpu.clock:.1}` | `5416.0 MHz`: un número fijo de decimales |
| `{mem.used:G,.1,nounit}` | `15.8`: solo el número |
| `{gpu0.temp:unit}` | `°C`: solo la unidad |
| `{gpu0.name:short}` | `RTX 4090`: el nombre sin la marca |
| `{cpu.load:raw}` | `37.42`: el valor sin formato |
| `{disk0.temp:name}` | La descripción del sensor, en el idioma de Monix |
| `{time:HH:mm:ss}` | La hora ([formato de hora de Windows](https://learn.microsoft.com/es-es/windows/win32/intl/hour--minute--and-second-format-pictures)) |
| `{date:dddd, d MMMM yyyy}` | La fecha en el idioma del sistema ([formato de fecha de Windows](https://learn.microsoft.com/es-es/windows/win32/intl/day--month--year--and-era-format-pictures)) |
| `{{` | Una `{` literal |

Un sensor que no existe en el PC muestra `--`, así que un tema sigue funcionando en equipos con menos discos u otra GPU.

## Colores

`#RGB`, `#RRGGBB`, `#RRGGBBAA` (el último par es la transparencia), `rgb(0,209,255)`, `rgba(0,209,255,0.5)` o `transparent`.

## Umbrales

`thresholds` cambia el color cuando el valor del `sensor` del elemento llega a un límite. Gana el umbral más alto alcanzado:

```json
"thresholds": [{ "value": 70, "color": "#FFB547" }, { "value": 90, "color": "#FF4D5E" }]
```

## Compartir

Mete la carpeta del tema (con un `preview.png` hecho con `Monix.exe --snapshot <tema> themes/<tema>/preview.png`) en un zip o en un pull request.

## Cristal líquido

Con `"backdrop": "wallpaper"` en el tema, Monix dibuja con la tarjeta gráfica cristal que deforma y desenfoca tu fondo de pantalla en vivo. Al cambiar de página, las tarjetas viejas se desvanecen antes de que aparezcan las nuevas, y las que coinciden se quedan en su sitio; al tocar, salen ondas. Entre las tarjetas el fondo se ve tal cual.

- `"type": "glass"`: pieza de cristal. `radius`, `blur` (desenfoque en píxeles, 7), `refraction` (cuánto curva los bordes, 1) y `color` (tinte; su transparencia manda).
- `"type": "liquid"`: recipiente que se llena según `sensor` (`min`, `max`). `direction`: `up` o `right`; `gradient`: color del fondo y de la superficie; `thresholds` funciona igual que en las barras.
- En el tema: `flow` (fuerza de las corrientes, 1; 0 = quietas) y `fps` (30, de 5 a 60; más es más fluido y gasta más procesador). Las gráficas y los líquidos avanzan de forma continua.
- `number_seconds` (2): cada cuánto cambian los números escritos. Muestran la media de ese tiempo y se quedan quietos entre cambios; con 0 siguen cada lectura. Para las frecuencias, `{cpu.clock:G}` escribe «5,3 GHz».

Texto y gráficas van siempre por encima del cristal. Caben 24 cristales y 32 líquidos por página.

**Qué fondo se ve:** el que haya detrás del panel. Si Wallpaper Engine solo está en otra pantalla, se usa una zona de esa, elegida para que no salgan iconos. Si no se puede leer el fondo, se usa `background_image`. Si Wallpaper Engine se pausa (por ejemplo, con una ventana maximizada), la imagen se queda quieta, pero dentro del cristal las corrientes la siguen moviendo.
