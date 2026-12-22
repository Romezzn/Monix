<p align="center"><img src="docs/logo.svg" width="150" alt="Logo de Monix"></p>

<h1 align="center">Monix</h1>

<p align="center"><b>Español</b> · <a href="README.en.md">English</a></p>

Un panel de sensores ligero para pantallas auxiliares: una alternativa libre y de código abierto al SensorPanel de AIDA64, escrita en Rust.

![Tema Default liquidglass](themes/default-liquidglass/preview.jpg)

| Historial | Almacenamiento |
|---|---|
| ![Página de historial](docs/history.jpg) | ![Página de almacenamiento](docs/storage.jpg) |

*Capturas con lecturas de ejemplo.*

- **Ligero:** un único ejecutable de unos 5 MB. Los temas clásicos usan unos 45 MB de RAM privada y casi 0 % de CPU, y solo se redibujan cuando cambian los valores. El cristal líquido animado va a 60 fps con cerca de un 10 % de un hilo de CPU y 110 MB (medido en un i9-14900KF con una RTX 4090).
- **Nativo:** sin .NET, sin LibreHardwareMonitor y sin otros programas en segundo plano.
- **Cualquier pantalla:** elige el monitor, el tamaño, la posición y la rotación. Puedes tener varios paneles en varias pantallas a la vez.
- **FPS del juego:** se miden con los avisos que publica el propio Windows, sin inyectar nada en el juego.
- **Páginas en carrusel:** cada tema puede tener varias páginas que rotan cada pocos segundos, con transición de deslizamiento o fundido.
- **Editor visual:** arrastra y suelta elementos, suelta sensores en vivo sobre el lienzo y mira cómo tu pantalla real se actualiza mientras editas.
- **Temas fáciles:** JSON sencillo con recarga en caliente. Guarda el archivo y el panel se actualiza al instante; si el tema tiene un error, se muestra en el propio panel.
- **En tu idioma:** interfaz, menús y nombres de sensores en español o inglés.

## Inicio rápido

Necesitas Windows 10 u 11.

1. Descarga el ZIP de la [última versión](https://github.com/Romezzn/Monix/releases/latest) y descomprime toda la carpeta (`Monix.exe` necesita `themes` al lado). También puedes [compilarlo](#compilar).
2. Ejecuta `Monix.exe`. Se abre en tu pantalla secundaria más pequeña (o en una ventana en la principal).
3. Haz clic derecho en el panel o en el icono de la bandeja para ver el menú (en una pantalla táctil, mantén el dedo pulsado).
4. Para cambiar de página: toca o haz clic en el panel (página siguiente), desliza o arrastra hacia la izquierda/arriba (siguiente) o hacia la derecha/abajo (anterior), o usa la rueda del ratón.

La primera vez, Monix crea `monix.json` junto al ejecutable.

## Idioma

Monix usa por defecto el idioma de Windows (español o inglés). Para cambiarlo, en el editor ve a **Pantallas → Idioma**, o pon `"language"` en `monix.json`:

```json
{ "language": "es" }
```

Valores: `auto` (idioma de Windows), `es` o `en`. Se traducen el editor, el menú de la bandeja, los mensajes de error, los nombres de los sensores y sus valores de texto (por ejemplo «Bueno», «Disco local»). Los **id** de los sensores (`cpu.load`, `vol.c.free`…) no cambian nunca, así que un tema funciona igual en cualquier idioma.

Los textos que escribes en un tema son tuyos y no se traducen. Un tema puede llevar los dos idiomas con `{lang:Memory|Memoria}`, como hace `default-liquidglass`; `default` (inglés) y `default-es` (español) son los temas clásicos.

## Editor

Ábrelo con **Abrir editor…** en el menú, ejecutando `Monix.exe` por segunda vez o con `Monix.exe --edit [tema]`.

![Editor visual](docs/editor-es.png)

- **Lienzo en vivo:** lo dibuja el mismo motor que el panel, con valores reales de los sensores.
- **Elementos:** clic para seleccionar, arrastra para mover y arrastra los tiradores para cambiar el tamaño (Mayús mantiene las proporciones). Mayús+clic o un recuadro de selección para elegir varios. Las flechas desplazan (Mayús = 10 px), Ctrl+D duplica, Supr elimina y Ctrl+Z / Ctrl+Y deshacen y rehacen.
- **Guías inteligentes** (activadas por defecto): al mover o redimensionar, los elementos se pegan a los bordes y centros de los demás elementos y de la pantalla, unas líneas rosas muestran qué está alineado y las separaciones se igualan solas (con la distancia a la vista). Mantén Alt para moverlo libremente. Si no hay nada cerca, se aplica la cuadrícula.
- **Pestaña Sensores:** busca entre todos los sensores detectados. Arrastra uno al lienzo para crear un texto, o sobre una barra, gráfica o indicador para conectarlo.
- **Grupos:** las capas van en carpetas, como en Photoshop. Selecciona elementos y pulsa Ctrl+G, o usa **Por tarjetas** para crear un grupo con cada tarjeta y su contenido. Ctrl+Mayús+G desagrupa.
  - 🔒 Los grupos bloqueados se mueven como una sola pieza y mantienen la formación. Un clic selecciona todo el grupo; con doble clic editas solo un elemento. Pulsa el candado para desbloquear el grupo y mover sus elementos por separado.
  - Arrastra las capas en la lista para reordenarlas o meterlas en una carpeta. Haz clic en una carpeta para seleccionar, renombrar, mover, duplicar o eliminar todo el grupo.
- **Tarjetas interactivas:** selecciona un grupo y pulsa **+ Vista** para darle otra vista a la tarjeta, tantas como quieras. Cada vista nueva empieza como copia de la que está abierta. En el panel, al tocar la tarjeta o hacer clic en ella se muestra su siguiente vista; si tocas en cualquier otro sitio, cambia la página. **Visible en** indica en qué vista sale cada elemento («Todas las vistas» para el fondo).
- **Secciones plegables:** pliega Páginas, Capas y Ajustes del tema para que la columna izquierda no sea tan larga.
- **Páginas y capa fija:** añade, reordena y duplica páginas. Los elementos de la capa fija aparecen en todas las páginas.
- **Pestaña Pantallas:** elige qué tema muestra cada pantalla, la rotación, el área, si está siempre visible, si las páginas cambian solas o a mano, y el idioma.
- **Modo En vivo** (activado por defecto): cada cambio se guarda y tus pantallas se actualizan al momento, también al elegir otro tema. Si lo desactivas, nada cambia en pantalla hasta pulsar **Aplicar cambios** (Ctrl+S).
- **Nuevo y Duplicar:** empieza un tema desde cero, con la resolución de tu pantalla, o a partir de una copia de otro tema.

El editor es un proceso aparte, así que solo usa memoria mientras está abierto.

## Estructura de carpetas

```
Monix.exe
monix.json            paneles: qué tema en qué pantalla
themes/<nombre>/      theme.json + imágenes (.png/.jpg) + fuentes (.ttf/.otf)
src/                  código fuente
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

| Clave | Significado |
|---|---|
| `update_ms` | Intervalo de actualización de los sensores, en milisegundos |
| `renderer` | `software` (menos memoria) o `gpu` |
| `language` | `auto` (idioma de Windows), `es` o `en` |
| `monitor` | `auto` (la pantalla secundaria más pequeña), `primary` (la principal), un número (`2` = DISPLAY2), una resolución (`1024x600`) o parte del nombre del monitor |
| `x`, `y`, `width`, `height` | Área opcional dentro de ese monitor (por defecto, toda la pantalla) |
| `rotation` | `0`, `90`, `180` o `270`, para pantallas montadas de lado |
| `fit` | `contain` mantiene las proporciones del tema; `stretch` llena la pantalla |
| `topmost` | Mantener el panel por encima de las demás ventanas |
| `page_change` | `auto`: las páginas rotan solas como un carrusel. `manual`: la página se queda fija hasta que tocas, deslizas, haces clic o giras la rueda |
| `enabled` | `false` oculta un panel sin borrarlo |

Para ver tus pantallas: `Monix.exe --monitors`.

## Sensores

`Monix.exe --sensors` (o **Listar sensores** en el menú) muestra todos los sensores detectados en tu PC, con su id y su valor actual.

| Grupo | Ejemplos |
|---|---|
| CPU | `cpu.load`, `cpu.load.3`, `cpu.load.max`, `cpu.clock`, `cpu.clock.max`, `cpu.name` |
| CPU (PawnIO) | `cpu.temp`, `cpu.temp.max`, `cpu.temp.avg`, `cpu.temp.core0`, `cpu.temp.ccd0` (AMD), `cpu.power`, `cpu.power.cores`, `cpu.voltage` |
| Placa base (PawnIO) | `mb.temp.system`, `mb.temp.cpu`, `mb.fan.cpu`, `mb.fan.sys`, `mb.fan.aux0`, `mb.volt.vcore`, `mb.volt.3vsb`, `mb.volt.vbat`, `mb.chip`, `mb.name` |
| Memoria | `mem.used`, `mem.total`, `mem.load`, `mem.commit.used`, `mem.pagefile.usage` |
| GPU (cualquier marca) | `gpu0.name`, `gpu0.load`, `gpu0.load.3d`, `gpu0.load.encode`, `gpu0.vram.used`, `gpu0.vram.load` |
| Juego en primer plano (administrador) | `fps`, `fps.app`; solo existen mientras un juego dibuja |
| GPU (NVIDIA) | `gpu0.temp`, `gpu0.clock.core`, `gpu0.clock.mem`, `gpu0.power`, `gpu0.fan`, `gpu0.pstate` |
| Volúmenes | `vol.c.free`, `vol.c.total`, `vol.c.usage`, `vol.c.label`, `vol.c.read`, `vol.c.write` |
| Discos | `disk0.model`, `disk0.temp`, `disk0.health`, `disk0.status`, `disk0.power_on`, `disk0.data_written`, `disk0.activity` |
| Red | `net.main.down`, `net.main.up`, `net.total.down`, `net.<adaptador>.down` |
| Sistema | `sys.uptime`, `sys.processes`, `sys.threads`, `battery.level` |
| Hora | `{time:HH:mm:ss}`, `{date:dddd, d MMMM}` (en el idioma de tu sistema) |

Notas:

- Los datos de salud (SMART) de los discos SATA necesitan ejecutar Monix como administrador. En los NVMe suele funcionar sin ello.
- Las temperaturas de la CPU y los sensores de la placa base necesitan el controlador gratuito y firmado [PawnIO](https://pawnio.eu) (`winget install namazso.PawnIO`) y Monix ejecutándose como administrador: haz clic derecho en el panel y elige **Reiniciar como administrador**. Si Monix funciona como administrador, **Iniciar con Windows** crea una tarea de inicio de sesión, de modo que arranca elevado sin aviso de UAC, también al abrir `Monix.exe` a mano. Windows no ofrece estos sensores a los programas normales; por eso hace falta un controlador.
- Monix solo *lee* los registros del hardware. Nunca cambia la velocidad de los ventiladores, las frecuencias ni los voltajes.
- Placas base compatibles: chips Nuvoton NCT6791D–NCT6799D (la mayoría de placas ASUS, ASRock y MSI). Los chips ITE (Gigabyte) se detectan, pero todavía no se leen. Los nombres de los voltajes son las entradas del chip; algunas placas añaden sus propios divisores.
- CPU compatibles: Intel (por núcleo, encapsulado, VID y consumo RAPL) y AMD Zen 1–5 (Tctl, CCD y consumo del encapsulado). El código de AMD aún no se ha probado en hardware real.

### Temas incluidos

![Los 16 temas](themes/galeria.jpg)

`default-liquidglass` es el tema por defecto: cristal líquido sobre tu fondo de pantalla en vivo, también el de Wallpaper Engine (detalles en [THEMES.es.md](THEMES.es.md)).

Además de `default` y `default-es` hay 16 temas con los textos en español, a 1024×600: `sistema-solar`, `agujero-negro`, `puente-de-mando`, `carta-celeste`, `ciudad-de-hilos`, `magma`, `reactor`, `neon-84`, `terminal`, `plano-tecnico`, `carreras`, `alta-fidelidad`, `montana`, `suizo`, `metro`, `periodico`.

- En los que tienen puntitos junto al disco (o junto a los planetas), toca esa zona para cambiar de disco o de dato.
- Se generan con `mockups/arte`: `escenas.py` dibuja los fondos, `construir.mjs` coloca los datos y `montar_temas.py` lo junta todo. Para un retoque basta el editor; si vuelves a generar un tema, se pierden los cambios hechos a mano.
- `neon-84` incluye la fuente Orbitron ([SIL Open Font License 1.1](themes/neon-84/OFL.txt)).

## Crear temas

Consulta [THEMES.es.md](THEMES.es.md). En resumen:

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

Para ver un tema sin pantalla, dibújalo en una imagen: `Monix.exe --snapshot default-es vista.png [página]`.

## Compilar

Necesitas [Rust](https://rustup.rs) y las herramientas de compilación de MSVC.

```powershell
git clone https://github.com/Romezzn/Monix.git
cd Monix\src
.\build.ps1        # compila en modo release y copia Monix.exe a la carpeta raíz
.\release.ps1      # crea el ZIP para publicar una versión
```

### Añadir un idioma

Todas las traducciones están en `src/i18n.rs`: una tabla por idioma con el texto en inglés como clave. Para añadir uno, copia la tabla `SPANISH`, tradúcela, añade el idioma a `Lang` y a `LANGUAGES`, y envía un pull request.

## Hoja de ruta

- [x] Motor del panel: varias pantallas, rotación, páginas con transiciones, recarga en caliente
- [x] Sensores: CPU, memoria, GPU, NVIDIA, volúmenes, discos y SMART, red, sistema
- [x] Editor visual (arrastrar y soltar, explorador de sensores en vivo, configuración de pantallas)
- [x] PawnIO: temperaturas de CPU (Intel/AMD), ventiladores, voltajes y temperaturas de la placa base (Super I/O Nuvoton)
- [x] Cristal líquido sobre el fondo de pantalla en vivo y FPS del juego
- [x] Traducción completa al español (editor, menús, nombres de sensores, documentación), con ajuste de idioma
- [ ] Chips Super I/O ITE (Gigabyte), % de ventiladores
- [ ] Temperaturas de GPU AMD e Intel

## Licencia

MIT. Los temas de `themes/` se comparten con la licencia que elija su autor (por defecto, MIT).

Los módulos de PawnIO incluidos desde `src/pawnio/` (IntelMSR, AMDFamily17, LpcIO) son binarios sin modificar de [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules), con licencia LGPL-2.1. Consulta `src/pawnio/COPYING`.
