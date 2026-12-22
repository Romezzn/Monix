//! Interface language. English is written in the code; other languages are
//! lookup tables keyed by the English text, so adding a language means adding
//! one table here and nothing else.
//!
//! `monix.json` → `"language": "auto" | "en" | "es"`. "auto" follows the
//! Windows display language.
//!
//! Sensor names and values are translated with the same tables. Names with a
//! variable part (a disk number, an adapter name...) use patterns where `{}`
//! stands for that part, e.g. `"Disk {} health"` → `"Disco {}: salud"`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En = 0,
    Es = 1,
}

/// Languages offered in the editor: (code, name in its own language).
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("es", "Español")];

static LANG: AtomicU8 = AtomicU8::new(0);

/// Applies the `language` setting ("auto", "en", "es"...).
pub fn set(code: &str) {
    let l = match code.trim().to_ascii_lowercase().as_str() {
        "en" | "english" => Lang::En,
        "es" | "spanish" | "español" => Lang::Es,
        _ => detect(),
    };
    LANG.store(l as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 { Lang::Es } else { Lang::En }
}

/// Changes every time the language changes (sensors re-translate their names).
pub fn generation() -> u8 {
    LANG.load(Ordering::Relaxed)
}

/// Windows display language.
pub fn detect() -> Lang {
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    match id & 0x3FF {
        0x0A => Lang::Es,
        _ => Lang::En,
    }
}

struct Table {
    exact: HashMap<&'static str, &'static str>,
    /// (prefix, suffix, translation) sorted so the most specific pattern wins.
    patterns: Vec<(&'static str, &'static str, &'static str)>,
}

fn table(l: Lang) -> Option<&'static Table> {
    static ES: OnceLock<Table> = OnceLock::new();
    match l {
        Lang::En => None,
        Lang::Es => Some(ES.get_or_init(|| build(SPANISH))),
    }
}

fn build(pairs: &'static [(&'static str, &'static str)]) -> Table {
    let mut exact = HashMap::new();
    let mut patterns = Vec::new();
    for &(en, tr) in pairs {
        exact.insert(en, tr);
        if en.matches("{}").count() == 1 {
            if let Some((pre, suf)) = en.split_once("{}") {
                patterns.push((pre, suf, tr));
            }
        }
    }
    patterns.sort_by_key(|(p, s, _)| std::cmp::Reverse(p.len() + s.len()));
    Table { exact, patterns }
}

/// Translates a fixed interface text. Returns the English text when there is
/// no translation.
pub fn tr(en: &'static str) -> &'static str {
    match table(lang()) {
        Some(t) => t.exact.get(en).copied().unwrap_or(en),
        None => en,
    }
}

/// Translates a format text and fills each `{}` in order:
/// `trf("Page {}", &[&3])` → "Página 3".
pub fn trf(en: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    let f = tr(en);
    let mut out = String::with_capacity(f.len() + 16);
    let mut args = args.iter();
    let mut rest = f;
    while let Some(i) = rest.find("{}") {
        out.push_str(&rest[..i]);
        if let Some(a) = args.next() {
            out.push_str(&a.to_string());
        }
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// Translates a text built at run time (sensor names, values): exact match
/// first, then the `{}` patterns.
pub fn text(en: &str) -> String {
    let Some(t) = table(lang()) else { return en.to_string() };
    if let Some(s) = t.exact.get(en) {
        return s.to_string();
    }
    for &(pre, suf, tr) in &t.patterns {
        if en.len() > pre.len() + suf.len() && en.starts_with(pre) && en.ends_with(suf) {
            let mid = &en[pre.len()..en.len() - suf.len()];
            return tr.replacen("{}", mid, 1);
        }
    }
    en.to_string()
}

/// Display name of an element type ("bar" → "barra").
pub fn kind(k: &str) -> &'static str {
    let en: &'static str = match k {
        "text" => "text",
        "bar" => "bar",
        "graph" => "graph",
        "gauge" => "gauge",
        "image" => "image",
        "rect" => "box",
        "glass" => "glass",
        "liquid" => "liquid",
        "ellipse" => "ellipse",
        "line" => "line",
        "pages" => "page dots",
        _ => "?",
    };
    tr(en)
}

/// Spanish. Keys are the exact English texts used in the code.
static SPANISH: &[(&str, &str)] = &[
    // ---------------------------------------------------------------- tray menu
    ("Open editor…", "Abrir editor…"),
    ("Restart as administrator (CPU temperatures, fans)", "Reiniciar como administrador (temperaturas de CPU, ventiladores)"),
    ("Next page", "Página siguiente"),
    ("Pause page rotation", "Pausar rotación de páginas"),
    ("Open themes folder", "Abrir carpeta de temas"),
    ("Edit monix.json", "Editar monix.json"),
    ("List sensors", "Listar sensores"),
    ("Reload", "Recargar"),
    ("Start with Windows", "Iniciar con Windows"),
    ("Exit", "Salir"),
    // ------------------------------------------------------------ panel errors
    ("Theme error: {}", "Error en el tema: {}"),
    ("Unknown option: {}", "Opción desconocida: {}"),
    ("Snapshot failed: {}", "No se pudo crear la imagen: {}"),
    ("Config error: {}", "Error en la configuración: {}"),
    ("Monitor \"{}\" not found. Showing a window on the primary screen.", "No se encontró el monitor \"{}\". Se muestra una ventana en la pantalla principal."),
    ("# Monix sensors. Use the id in themes, e.g. \"text\": \"{cpu.load}\" or \"sensor\": \"gpu0.temp\".", "# Sensores de Monix. Usa el id en los temas, p. ej. \"text\": \"{cpu.load}\" o \"sensor\": \"gpu0.temp\"."),
    // ------------------------------------------------------------------ editor
    ("Monix Editor", "Editor de Monix"),
    ("Monix Editor - {}", "Editor de Monix - {}"),
    ("Live", "En vivo"),
    ("Your screens show every change at once, including the theme you choose", "Tus pantallas muestran cada cambio al momento, también el tema que elijas"),
    ("Not saved: the theme file has an error. Fix it in a text editor first.", "No guardado: el archivo del tema tiene un error. Corrígelo primero en un editor de texto."),
    ("Saved {}", "Guardado {}"),
    ("Save failed: {}", "Error al guardar: {}"),
    ("Changes applied", "Cambios aplicados"),
    ("Apply changes", "Aplicar cambios"),
    ("Apply the changes first.", "Aplica antes los cambios."),
    ("Could not save monix.json: {}", "No se pudo guardar monix.json: {}"),
    ("Could not copy the image: {}", "No se pudo copiar la imagen: {}"),
    ("Images", "Imágenes"),
    ("All files", "Todos los archivos"),
    ("Choose a name", "Elige un nombre"),
    ("A theme called \"{}\" already exists", "Ya existe un tema llamado \"{}\""),
    ("theme.json changed on disk: reloaded", "theme.json cambió en el disco: recargado"),
    ("Theme", "Tema"),
    ("New…", "Nuevo…"),
    ("My theme", "Mi tema"),
    ("Duplicate…", "Duplicar…"),
    ("{} copy", "{} (copia)"),
    ("Folder", "Carpeta"),
    ("Open the theme folder", "Abrir la carpeta del tema"),
    ("↶ Undo", "↶ Deshacer"),
    ("↷ Redo", "↷ Rehacer"),
    ("Save", "Guardar"),
    ("Grid snap", "Paso de cuadrícula"),
    ("Smart guides", "Guías inteligentes"),
    ("Snap to the edges and centers of other elements and of the screen, and keep the spacing even. Hold Alt to move freely.", "Se pega a los bordes y centros de los demás elementos y de la pantalla, e iguala las separaciones. Mantén Alt para moverlo libremente."),
    ("Grid", "Cuadrícula"),
    ("Fit", "Encajar"),
    ("Zoom", "Zoom"),
    ("Add:", "Añadir:"),
    ("T  Text", "T  Texto"),
    ("Text with sensor values, e.g. CPU {cpu.load}", "Texto con valores de sensores, p. ej. CPU {cpu.load}"),
    ("▬  Bar", "▬  Barra"),
    ("Progress bar", "Barra de progreso"),
    ("📈 Graph", "📈 Gráfica"),
    ("History graph", "Gráfica de historial"),
    ("◔  Gauge", "◔  Indicador"),
    ("Arc gauge", "Indicador de arco"),
    ("🖼 Image", "🖼 Imagen"),
    ("Picture from a file", "Imagen desde un archivo"),
    ("▭  Box", "▭  Caja"),
    ("Rectangle / card", "Rectángulo / tarjeta"),
    ("◯  Circle", "◯  Círculo"),
    ("Ellipse", "Elipse"),
    ("╱  Line", "╱  Línea"),
    ("Line", "Línea"),
    ("•••  Page dots", "•••  Puntos de página"),
    ("Page indicator", "Indicador de página"),
    ("Drag to move · handles resize · Shift+click multi-select · arrows nudge · Ctrl+D duplicate · Del delete · Ctrl+wheel zoom · middle-drag pan · Alt moves freely · double-click edits one element of a locked group · drop sensors from the Sensors tab",
     "Arrastra para mover · tiradores para redimensionar · Mayús+clic selección múltiple · flechas para desplazar · Ctrl+D duplicar · Supr eliminar · Ctrl+rueda zoom · botón central para mover la vista · Alt mueve sin imán · doble clic edita un elemento de un grupo bloqueado · suelta sensores desde la pestaña Sensores"),
    ("Pages", "Páginas"),
    ("Pages ({})", "Páginas ({})"),
    ("Layers ({})", "Capas ({})"),
    ("Page change", "Cambio de página"),
    ("Automatic (slider)", "Automático (carrusel)"),
    ("Manual (tap, swipe or click)", "Manual (tocar, deslizar o clic)"),
    ("★ Overlay (on every page)", "★ Capa fija (en todas las páginas)"),
    ("Page {}", "Página {}"),
    ("Delete page", "Eliminar página"),
    ("+ Page", "+ Página"),
    ("Duplicate page", "Duplicar página"),
    ("Name", "Nombre"),
    ("Seconds", "Segundos"),
    ("theme default", "valor del tema"),
    ("Background", "Fondo"),
    ("Layers", "Capas"),
    ("Theme settings", "Ajustes del tema"),
    ("Empty. Use the Add buttons above.", "Vacío. Usa los botones de Añadir de arriba."),
    ("Send backward", "Enviar atrás"),
    ("Bring forward", "Traer adelante"),
    ("Author", "Autor"),
    ("Size", "Tamaño"),
    ("Common sizes…", "Tamaños comunes…"),
    ("Image", "Imagen"),
    ("Font", "Fuente"),
    ("Text color", "Color del texto"),
    ("Page seconds", "Segundos por página"),
    ("Transition", "Transición"),
    ("Slide", "Deslizar"),
    ("Fade", "Fundido"),
    ("None", "Ninguna"),
    ("Duration", "Duración"),
    ("Properties", "Propiedades"),
    ("Sensors", "Sensores"),
    ("Screens", "Pantallas"),
    ("Select an element on the canvas or in Layers.\n\nTip: drag a sensor from the Sensors tab onto the canvas to create a text, or onto an element to connect it.",
     "Selecciona un elemento en el lienzo o en Capas.\n\nConsejo: arrastra un sensor desde la pestaña Sensores al lienzo para crear un texto, o sobre un elemento para conectarlo."),
    ("{} elements selected", "{} elementos seleccionados"),
    ("Align", "Alinear"),
    ("⇤ Left", "⇤ Izquierda"),
    ("↔ Center", "↔ Centro"),
    ("⇥ Right", "⇥ Derecha"),
    ("⤒ Top", "⤒ Arriba"),
    ("↕ Middle", "↕ Medio"),
    ("⤓ Bottom", "⤓ Abajo"),
    ("Delete selected", "Eliminar selección"),
    ("Position", "Posición"),
    ("w = 0: auto width, x is the anchor", "w = 0: ancho automático, x es el ancla"),
    ("text wraps inside the box", "el texto se ajusta dentro de la caja"),
    ("Sensor", "Sensor"),
    ("Text", "Texto"),
    ("Weight", "Peso"),
    ("Thin", "Fina"),
    ("Light", "Ligera"),
    ("Normal", "Normal"),
    ("Medium", "Media"),
    ("Semibold", "Seminegrita"),
    ("Bold", "Negrita"),
    ("Black", "Extranegrita"),
    ("Style", "Estilo"),
    ("Italic", "Cursiva"),
    ("Left", "Izquierda"),
    ("Center", "Centro"),
    ("Right", "Derecha"),
    ("Vertical", "Vertical"),
    ("Top", "Arriba"),
    ("Middle", "Medio"),
    ("Bottom", "Abajo"),
    ("Color", "Color"),
    ("Shadow", "Sombra"),
    ("Min", "Mín"),
    ("Max", "Máx"),
    ("Direction", "Dirección"),
    ("→ Right", "→ Derecha"),
    ("← Left", "← Izquierda"),
    ("↑ Up", "↑ Arriba"),
    ("↓ Down", "↓ Abajo"),
    ("Radius", "Radio"),
    ("Segments", "Segmentos"),
    ("Flat ends", "Extremos rectos"),
    ("Moves with sensor", "Se mueve con el sensor"),
    ("Pixels it travels as the sensor goes from its minimum to its maximum", "Píxeles que recorre cuando el sensor va de su mínimo a su máximo"),
    ("Gap", "Separación"),
    ("Border", "Borde"),
    ("Samples", "Muestras"),
    ("Thickness", "Grosor"),
    ("Fill", "Relleno"),
    ("Start angle", "Ángulo inicial"),
    ("Sweep", "Recorrido"),
    ("Needle", "Aguja"),
    ("Needle image", "Imagen de aguja"),
    ("File", "Archivo"),
    ("Border width", "Ancho del borde"),
    ("Current", "Actual"),
    ("Others", "Resto"),
    ("Opacity", "Opacidad"),
    ("Gradient (colors along the bar)", "Degradado (colores a lo largo de la barra)"),
    ("Thresholds (color when the sensor ≥ value)", "Umbrales (color cuando el sensor ≥ valor)"),
    ("Duplicate", "Duplicar"),
    ("Delete", "Eliminar"),
    ("Move to page", "Mover a la página"),
    ("Move to overlay", "Mover a la capa fija"),
    ("Overlay elements appear on every page", "Los elementos de la capa fija aparecen en todas las páginas"),
    ("Search sensors (e.g. temp, gpu0, vol.c)", "Buscar sensores (p. ej. temp, gpu0, vol.c)"),
    ("Drag a sensor onto the canvas. Double-click adds it as text.", "Arrastra un sensor al lienzo. Doble clic lo añade como texto."),
    ("CPU temperatures and motherboard sensors are off: {}. Right-click the panel → \"Restart as administrator\" (needs the free PawnIO driver).",
     "Las temperaturas de la CPU y los sensores de la placa base están desactivados: {}. Clic derecho en el panel → \"Reiniciar como administrador\" (necesita el controlador gratuito PawnIO)."),
    ("Add as text", "Añadir como texto"),
    ("Use in selected element", "Usar en el elemento seleccionado"),
    ("Copy {}", "Copiar {}"),
    ("Hello {cpu.name}", "Hola {cpu.name}"),
    ("Off = default", "Desactivado = predeterminado"),
    ("default", "predeterminado"),
    ("Connected {}", "Conectado {}"),
    ("Which theme each screen shows (monix.json). In Live mode, changes show at once.", "Qué tema muestra cada pantalla (monix.json). Con En vivo activado, los cambios se ven al momento."),
    ("⟳ Detect screens", "⟳ Detectar pantallas"),
    (" (primary)", " (principal)"),
    ("Enabled", "Activado"),
    ("Screen", "Pantalla"),
    ("auto (smallest secondary)", "auto (la secundaria más pequeña)"),
    ("primary", "principal"),
    ("auto", "auto"),
    ("Rotation", "Rotación"),
    ("Keep proportions", "Mantener proporciones"),
    ("Stretch", "Estirar"),
    ("Always on top", "Siempre visible"),
    ("Area", "Área"),
    ("Custom area inside the screen", "Área personalizada dentro de la pantalla"),
    ("Remove panel", "Quitar panel"),
    ("+ Add panel", "+ Añadir panel"),
    ("Refresh", "Actualización"),
    ("Renderer", "Renderizado"),
    ("Software (least memory)", "Software (menos memoria)"),
    ("Language", "Idioma"),
    ("Automatic (Windows)", "Automático (Windows)"),
    ("Editing: Overlay (shown on every page)", "Editando: capa fija (visible en todas las páginas)"),
    ("Editing: page {} of {}", "Editando: página {} de {}"),
    ("Duplicate theme", "Duplicar tema"),
    ("New theme", "Nuevo tema"),
    ("{} × {}  (screen {}: {})", "{} × {}  (pantalla {}: {})"),
    ("Create", "Crear"),
    ("Unsaved changes", "Cambios sin guardar"),
    ("Save the changes to \"{}\"?", "¿Guardar los cambios en \"{}\"?"),
    ("Discard", "Descartar"),
    ("Cancel", "Cancelar"),
    ("drop a sensor here", "suelta un sensor aquí"),
    ("not found on this PC", "no existe en este PC"),
    ("+ Color", "+ Color"),
    ("+ Threshold", "+ Umbral"),
    // element kinds (layers list)
    ("text", "texto"),
    ("bar", "barra"),
    ("graph", "gráfica"),
    ("gauge", "indicador"),
    ("image", "imagen"),
    ("box", "caja"),
    ("ellipse", "elipse"),
    ("glass", "cristal"),
    ("liquid", "líquido"),
    ("▢  Glass", "▢  Cristal"),
    ("◒  Liquid", "◒  Líquido"),
    ("Liquid glass over your wallpaper", "Cristal líquido sobre tu fondo de pantalla"),
    ("Vessel that fills up with a sensor", "Recipiente que se llena según un sensor"),
    ("Tint", "Tinte"),
    ("Blur", "Desenfoque"),
    ("Refraction", "Refracción"),
    ("Liquid glass", "Cristal líquido"),
    ("Over your wallpaper", "Sobre tu fondo de pantalla"),
    ("Currents", "Corrientes"),
    ("Smoothness", "Fluidez"),
    ("Numbers change every", "Los números cambian cada"),
    ("line", "línea"),
    ("page dots", "puntos de página"),
    // ------------------------------------------------------------ sensor groups
    ("System", "Sistema"),
    ("Memory", "Memoria"),
    ("Battery", "Batería"),
    ("Network", "Red"),
    ("Volumes", "Volúmenes"),
    ("Disks", "Discos"),
    ("Motherboard", "Placa base"),
    // ------------------------------------------------------------- sensor names
    ("CPU name", "Nombre de la CPU"),
    ("CPU load", "Carga de la CPU"),
    ("Thread #{} load", "Carga del hilo #{}"),
    ("CPU max thread load", "Carga máxima de un hilo"),
    ("Logical processors", "Procesadores lógicos"),
    ("CPU clock", "Frecuencia de la CPU"),
    ("Thread #{} clock", "Frecuencia del hilo #{}"),
    ("CPU max clock", "Frecuencia máxima de la CPU"),
    ("CPU base clock", "Frecuencia base de la CPU"),
    ("Processes", "Procesos"),
    ("Threads", "Hilos"),
    ("Handles", "Identificadores"),
    ("Context switches/s", "Cambios de contexto/s"),
    ("Page file usage", "Uso del archivo de paginación"),
    ("Uptime", "Tiempo encendido"),
    ("RAM total", "RAM total"),
    ("RAM used", "RAM usada"),
    ("RAM available", "RAM disponible"),
    ("RAM usage", "Uso de RAM"),
    ("Commit limit", "Límite de memoria comprometida"),
    ("Committed", "Memoria comprometida"),
    ("Commit usage", "Uso de memoria comprometida"),
    ("Battery level", "Nivel de batería"),
    ("Power source", "Fuente de alimentación"),
    ("Battery time left", "Tiempo restante de batería"),
    ("Total download", "Descarga total"),
    ("Total upload", "Subida total"),
    ("Total downloaded", "Total descargado"),
    ("Total uploaded", "Total subido"),
    ("Main adapter down", "Adaptador principal: descarga"),
    ("Main adapter up", "Adaptador principal: subida"),
    ("Main adapter total_down", "Adaptador principal: descargado"),
    ("Main adapter total_up", "Adaptador principal: subido"),
    ("Main adapter name", "Adaptador principal: nombre"),
    ("{} name", "{}: nombre"),
    ("{} adapter", "{}: adaptador"),
    ("{} download", "{}: descarga"),
    ("{} upload", "{}: subida"),
    ("{} downloaded", "{}: descargado"),
    ("{} uploaded", "{}: subido"),
    ("{} link speed", "{}: velocidad del enlace"),
    ("{} label", "{} etiqueta"),
    ("{} file system", "{} sistema de archivos"),
    ("{} type", "{} tipo"),
    ("{} capacity", "{} capacidad"),
    ("{} free", "{} libre"),
    ("{} used", "{} usado"),
    ("{} usage", "{} uso"),
    ("{} free %", "{} libre %"),
    ("{} physical disk #", "{} n.º de disco físico"),
    ("{} read speed", "{} velocidad de lectura"),
    ("{} write speed", "{} velocidad de escritura"),
    ("Disk {} model", "Disco {}: modelo"),
    ("Disk {} interface", "Disco {}: interfaz"),
    ("Disk {} size", "Disco {}: tamaño"),
    ("Disk {} volumes", "Disco {}: volúmenes"),
    ("Disk {} temperature", "Disco {}: temperatura"),
    ("Disk {} health", "Disco {}: salud"),
    ("Disk {} power-on time", "Disco {}: horas encendido"),
    ("Disk {} power cycles", "Disco {}: ciclos de encendido"),
    ("Disk {} unsafe shutdowns", "Disco {}: apagados inesperados"),
    ("Disk {} media errors", "Disco {}: errores del medio"),
    ("Disk {} reallocated sectors", "Disco {}: sectores reasignados"),
    ("Disk {} data read (lifetime)", "Disco {}: datos leídos (total)"),
    ("Disk {} data written (lifetime)", "Disco {}: datos escritos (total)"),
    ("Disk {} status", "Disco {}: estado"),
    ("Disk {} read speed", "Disco {}: velocidad de lectura"),
    ("Disk {} write speed", "Disco {}: velocidad de escritura"),
    ("Disk {} activity", "Disco {}: actividad"),
    ("GPU {} name", "GPU {}: nombre"),
    ("GPU {} load", "GPU {}: carga"),
    ("GPU {} 3d load", "GPU {}: carga 3D"),
    ("GPU {} copy load", "GPU {}: carga de copia"),
    ("GPU {} decode load", "GPU {}: carga de decodificación"),
    ("GPU {} encode load", "GPU {}: carga de codificación"),
    ("GPU {} compute load", "GPU {}: carga de cómputo"),
    ("GPU {} VRAM total", "GPU {}: VRAM total"),
    ("GPU {} VRAM used", "GPU {}: VRAM usada"),
    ("GPU {} VRAM usage", "GPU {}: uso de VRAM"),
    ("GPU {} VRAM free", "GPU {}: VRAM libre"),
    ("GPU {} shared memory used", "GPU {}: memoria compartida usada"),
    ("GPU {} temperature", "GPU {}: temperatura"),
    ("GPU {} core clock", "GPU {}: frecuencia del núcleo"),
    ("GPU {} mem clock", "GPU {}: frecuencia de la memoria"),
    ("GPU {} video clock", "GPU {}: frecuencia de vídeo"),
    ("GPU {} max core clock", "GPU {}: frecuencia máxima del núcleo"),
    ("GPU {} power", "GPU {}: consumo"),
    ("GPU {} power limit", "GPU {}: límite de consumo"),
    ("GPU {} fan", "GPU {}: ventilador"),
    ("GPU {} core load (driver)", "GPU {}: carga del núcleo (controlador)"),
    ("GPU {} memory controller load", "GPU {}: carga del controlador de memoria"),
    ("GPU {} NVENC load", "GPU {}: carga NVENC"),
    ("GPU {} NVDEC load", "GPU {}: carga NVDEC"),
    ("GPU {} performance state", "GPU {}: estado de rendimiento"),
    ("GPU {} driver", "GPU {}: controlador"),
    ("P-Core #{} temperature", "Temperatura del núcleo P #{}"),
    ("E-Core #{} temperature", "Temperatura del núcleo E #{}"),
    ("Core #{} temperature", "Temperatura del núcleo #{}"),
    ("CCD{} temperature", "Temperatura CCD{}"),
    ("CPU package temperature", "Temperatura del encapsulado de la CPU"),
    ("CPU temperature (Tctl)", "Temperatura de la CPU (Tctl)"),
    ("CPU TjMax", "TjMax de la CPU"),
    ("CPU core voltage (VID)", "Voltaje de núcleo de la CPU (VID)"),
    ("CPU package power", "Consumo del encapsulado de la CPU"),
    ("CPU cores power", "Consumo de los núcleos de la CPU"),
    ("CPU hottest core", "Núcleo más caliente de la CPU"),
    ("CPU average core temperature", "Temperatura media de los núcleos"),
    ("Sensor chip", "Chip de sensores"),
    ("CPU Vcore", "Vcore de la CPU"),
    ("+3.3V standby", "+3.3V en espera"),
    ("CMOS battery", "Pila CMOS"),
    ("Motherboard (SYSTIN)", "Placa base (SYSTIN)"),
    ("CPU socket (CPUTIN)", "Zócalo de la CPU (CPUTIN)"),
    ("System fan (SYSFAN)", "Ventilador del sistema (SYSFAN)"),
    ("CPU fan", "Ventilador de la CPU"),
    ("Fan AUX{}", "Ventilador AUX{}"),
    ("Frames per second", "Fotogramas por segundo"),
    ("Game", "Juego"),
    ("Program", "Programa"),
    ("Driver sensors (PawnIO)", "Sensores del controlador (PawnIO)"),
    // ------------------------------------------------------------ layer groups
    ("Group", "Grupo"),
    ("Ungroup", "Desagrupar"),
    ("By cards", "Por tarjetas"),
    ("Put the selected elements in a folder (Ctrl+G)", "Mete los elementos seleccionados en una carpeta (Ctrl+G)"),
    ("Make a group from each card (a box) and everything on top of it", "Crea un grupo con cada tarjeta (una caja) y todo lo que tiene encima"),
    ("Group \"{}\" created", "Grupo «{}» creado"),
    ("{} groups created", "Grupos creados: {}"),
    ("No ungrouped cards found: a card is a box with elements on top.", "No hay tarjetas sin agrupar: una tarjeta es una caja con elementos encima."),
    ("Locked: its elements move together. Click to unlock.", "Bloqueado: sus elementos se mueven juntos. Clic para desbloquear."),
    ("Unlocked: its elements move freely. Click to lock.", "Desbloqueado: sus elementos se mueven por separado. Clic para bloquear."),
    ("🔒 Lock the layout", "🔒 Bloquear la formación"),
    ("The elements of the group always move together and keep their places", "Los elementos del grupo se mueven siempre juntos y conservan su sitio"),
    ("Double-click an element on the canvas to edit only that one.", "Haz doble clic en un elemento del lienzo para editar solo ese."),
    ("In a locked group: unlock it (🔒 in Layers) to move or resize this element.", "Está en un grupo bloqueado: desbloquéalo (🔒 en Capas) para mover este elemento o cambiar su tamaño."),
    ("{} elements", "{} elementos"),
    ("Views", "Vistas"),
    ("+ View", "+ Vista"),
    ("Delete view", "Eliminar vista"),
    ("All views", "Todas las vistas"),
    ("View {}", "Vista {}"),
    ("Visible in", "Visible en"),
    ("Add a view to this card, starting as a copy of the open one. On the panel, tapping the card shows the next view.", "Añade una vista a esta tarjeta, empezando con una copia de la que está abierta. En el panel, al tocar la tarjeta se muestra la siguiente."),
    ("Interactive card: tapping it on the panel shows the next view.", "Tarjeta interactiva: al tocarla en el panel muestra la siguiente vista."),
    // ------------------------------------------------------------ sensor values
    ("Local disk", "Disco local"),
    ("Removable", "Extraíble"),
    ("Fixed", "Fijo"),
    ("Good", "Bueno"),
    ("Caution", "Precaución"),
    ("Warning", "Alerta"),
    ("AC", "Red eléctrica"),
    ("Not detected", "No detectado"),
    ("Unknown", "Desconocido"),
    ("File-backed", "Archivo"),
    ("Spaces", "Espacios de almacenamiento"),
    ("ITE IT{} (not supported yet)", "ITE IT{} (aún no compatible)"),
    ("PawnIO not installed", "PawnIO no está instalado"),
    ("Run Monix as administrator", "Ejecuta Monix como administrador"),
    ("Active", "Activo"),
    ("Error: {}", "Error: {}"),
];
