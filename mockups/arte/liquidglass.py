"""Genera themes/default-liquidglass: tema y fondo de reserva (para cuando no
se puede leer el fondo de pantalla)."""
import json, os
import numpy as np
from PIL import Image

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "themes", "default-liquidglass")
os.makedirs(OUT, exist_ok=True)

DIM, WHITE = "#FFFFFFB8", "#FFFFFF"
CPU, GPU = ["#0A35E8", "#35E6FF"], ["#6A12D8", "#FF6BD6"]
RAM, DISK = ["#007A6B", "#5CFFC0"], ["#D8480A", "#FFD15C"]
HOT = [{"value": 88, "color": "#FFB02E"}, {"value": 96, "color": "#FF4055"}]
HOTT = [{"value": 75, "color": "#FFC861"}, {"value": 90, "color": "#FF7A86"}]


def T(x, y, text, size=15, color=WHITE, weight=None, align="left", **k):
    e = dict(type="text", x=x, y=y, text=text, size=size, color=color, align=align, **k)
    if weight:
        e["weight"] = weight
    return e


def glass(x, y, w, h, r=30, **k):
    return dict(type="glass", x=x, y=y, w=w, h=h, radius=r, blur=2.5, **k)


def liquid(x, y, w, h, r, sensor, grad, up=False, hot=HOT, **k):
    return dict(type="liquid", x=x, y=y, w=w, h=h, radius=r, sensor=sensor, gradient=grad, direction="up" if up else "right", thresholds=hot, **k)


def graph(x, y, w, h, sensor, c, fill="38", **k):
    return dict(type="graph", x=x, y=y, w=w, h=h, sensor=sensor, color=c, fill=c + fill, thickness=2.4, **k)


def group(name, *els, view=0):
    out = []
    for e in els:
        for i in e if isinstance(e, list) else [e]:
            i.setdefault("group", name)
            i["locked"] = True
            if view:
                i["view"] = view
            out.append(i)
    return out


def row(x0, x1, y, label, value, color=WHITE, **k):
    return [T(x0, y, label, 15, DIM), T(x1, y - 2, value, 17, color, "semibold", "right", **k)]


def chip(x, title, name, load, temp, grad, rows):
    r = x + 456
    y0, step = (142, 28) if len(rows) < 4 else (138, 25)
    return group(title, glass(x, 84, 476, 250),
        liquid(x + 20, 114, 190, 190, 95, load, grad, up=True, min=0, max=100),
        T(x + 115, 160, "{%s:nounit}%%" % load, 54, WHITE, "semibold", "center"),
        T(x + 115, 232, "{%s}" % temp, 20, WHITE, "semibold", "center", sensor=temp, thresholds=HOTT),
        T(x + 236, 102, title, 20, WHITE, "bold"), T(r, 107, name, 14, DIM, align="right"),
        *[row(x + 236, r, y0 + step * i, a, b, **k) for i, (a, b, *o) in enumerate(rows) for k in (o or [{}])],
        graph(x + 236, 236, 220, 78, load, grad[1], min=0, max=100))


overlay = group("Barra", glass(24, 18, 976, 52, 26),
    T(50, 28, "RomeZz", 23, WHITE, "bold"),
    T(512, 33, "{date:dddd, d MMMM}", 16, DIM, "semibold", "center"),
    T(976, 25, "{time:HH:mm}", 28, WHITE, "semibold", "right"))
overlay += group("Páginas", glass(462, 566, 100, 22, 11), dict(type="pages", x=462, y=573, w=100, h=8, color=WHITE, background="#FFFFFF50"))

resumen = chip(24, "CPU", "{cpu.name:short}", "cpu.load", "cpu.temp", CPU,
    [("{lang:Clock|Frecuencia}", "{cpu.clock:G}"), ("{lang:Power|Consumo}", "{cpu.power:0}"), ("{lang:Threads|Hilos}", "{cpu.threads}")])
resumen += chip(524, "GPU", "{gpu0.name:short}", "gpu0.load", "gpu0.temp", GPU,
    [("FPS", "{fps:nounit}", dict(color=GPU[1])), ("{lang:Clock|Frecuencia}", "{gpu0.clock.core:G}"), ("{lang:Power|Consumo}", "{gpu0.power:0}"), ("VRAM", "{gpu0.vram.used:G,.1,nounit} / {gpu0.vram.total:G,.0}")])
resumen += group("Memoria", glass(24, 348, 310, 206),
    T(46, 364, "{lang:Memory|Memoria}", 18, WHITE, "bold"), T(312, 367, "{mem.load}", 15, DIM, "semibold", "right"),
    T(46, 390, "{mem.used:G,.1,nounit}", 46, WHITE, "semibold"), T(312, 418, "GB {lang:of|de} {mem.total:G,.0}", 15, DIM, align="right"),
    liquid(44, 458, 270, 38, 19, "mem.load", RAM, min=0, max=100),
    row(46, 312, 514, "{lang:Committed|Comprometida}", "{mem.commit.used:G,.1}"))
resumen += group("Red", glass(357, 348, 310, 206),
    T(379, 364, "{lang:Network|Red}", 18, WHITE, "bold"), T(645, 367, "{net.main.name}", 13, DIM, align="right"),
    T(379, 394, "{lang:Down|Bajada}", 13, DIM), T(379, 409, "{net.main.down}", 23, "#8DF3FF", "semibold"),
    T(520, 394, "{lang:Up|Subida}", 13, DIM), T(520, 409, "{net.main.up}", 23, "#FFA6E6", "semibold"),
    graph(379, 452, 266, 82, "net.main.down", "#35E6FF"), graph(379, 452, 266, 82, "net.main.up", "#FF6BD6", "20"))
D = "Unidades"
disco = group(D, glass(690, 348, 310, 206))
disco += group(D, T(712, 364, "{lang:Drive|Disco} C", 18, WHITE, "bold"), T(978, 367, "{disk0.temp}", 15, DIM, "semibold", "right"),
    T(712, 390, "{vol.c.free:G,.0,nounit}", 46, WHITE, "semibold"), T(978, 418, "{lang:GB free of|GB libres de} {vol.c.total:G,.0}", 15, DIM, align="right"),
    liquid(710, 458, 270, 38, 19, "vol.c.usage", DISK, min=0, max=100),
    row(712, 978, 508, "{lang:Health|Salud}", "{disk0.health}"), view=1)
for v, letters in ((2, "cde"), (3, "fgh")):
    disco += group(D, T(712, 364, "{lang:Drives|Discos}", 18, WHITE, "bold"), T(978, 367, "%s – %s" % (letters[0].upper(), letters[2].upper()), 15, DIM, "semibold", "right"),
        *[[T(712, 393 + 47 * i, l.upper(), 17, WHITE, "bold"), T(736, 395 + 47 * i, "{vol.%s.label}" % l, 14, DIM),
           T(978, 394 + 47 * i, "{vol.%s.free} {lang:free|libres}" % l, 14, WHITE, "semibold", "right"),
           liquid(710, 416 + 47 * i, 270, 15, 7.5, "vol.%s.usage" % l, DISK, min=0, max=100)] for i, l in enumerate(letters)], view=v)
disco += group(D, dict(type="pages", x=815, y=538, w=60, h=6, color=WHITE, background="#FFFFFF50"))
resumen += disco


def hist(x, y, name, title, sensor, c):
    return group(name, glass(x, y, 476, 228), T(x + 24, y + 18, title, 18, WHITE, "bold"),
        T(x + 452, y + 10, "{%s}" % sensor, 30, WHITE, "semibold", "right"),
        graph(x + 22, y + 58, 432, 150, sensor, c, min=0, max=100))


historial = hist(24, 84, "Carga CPU", "{lang:CPU load|Carga de la CPU}", "cpu.load", CPU[1])
historial += hist(524, 84, "Carga GPU", "{lang:GPU load|Carga de la GPU}", "gpu0.load", GPU[1])
historial += hist(24, 326, "Temperatura GPU", "{lang:GPU temperature|Temperatura de la GPU}", "gpu0.temp", DISK[1])
historial += hist(524, 326, "Actividad disco", "{lang:Disk activity|Actividad del disco}", "disk0.activity", RAM[1])

disc = [glass(24, 84, 976, 470, 34), T(50, 102, "{lang:Storage|Almacenamiento}", 20, WHITE, "bold")]
for i, l in enumerate("cdefgh"):
    x = 50 + 157 * i
    disc += [liquid(x, 150, 139, 286, 40, "vol.%s.usage" % l, DISK if i % 2 == 0 else CPU, up=True, min=0, max=100),
             T(x + 69.5, 168, l.upper(), 34, WHITE, "bold", "center"),
             T(x + 69.5, 276, "{vol.%s.usage}" % l, 28, WHITE, "semibold", "center"),
             T(x + 69.5, 448, "{vol.%s.free}" % l, 19, WHITE, "semibold", "center"),
             T(x + 69.5, 473, "{lang:free of|libres de} {vol.%s.total}" % l, 13, DIM, align="center"),
             T(x, 497, "{vol.%s.label}" % l, 13, DIM, align="center", w=139, h=20)]

tema = dict(name="Default liquidglass", author="Monix", width=1024, height=600, background="#0B1026", background_image="fondo.jpg",
    backdrop="wallpaper", fps=60, color="#FFFFFF", font="Segoe UI", page_duration=14,
    overlay=overlay, pages=[dict(name="{}".format(n), elements=e) for n, e in (("Resumen", resumen), ("Historial", historial), ("Almacenamiento", group("Volúmenes", disc)))])
json.dump(tema, open(os.path.join(OUT, "theme.json"), "w", encoding="utf-8"), ensure_ascii=False, indent=2)

# Nebulosa de reserva: ruido deformado con ruido.
W, H = 1536, 900
rng = np.random.default_rng(11)


def noise(x, y, seed):
    g = np.random.default_rng(seed).random((256, 256))
    xi, yi = np.floor(x).astype(int), np.floor(y).astype(int)
    fx, fy = x - xi, y - yi
    fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    a, b = g[yi % 256, xi % 256], g[yi % 256, (xi + 1) % 256]
    c, d = g[(yi + 1) % 256, xi % 256], g[(yi + 1) % 256, (xi + 1) % 256]
    return (a + (b - a) * fx) * (1 - fy) + (c + (d - c) * fx) * fy


def fbm(x, y, s, n=7):
    return sum(noise(x * 2 ** i, y * 2 ** i, s + i) / 2 ** (i + 1) for i in range(n))


y, x = np.mgrid[0:H, 0:W] / 300.0
q, r = fbm(x, y, 1), fbm(x + 5, y + 2, 20)
f = fbm(x + 2.6 * q, y + 2.6 * r, 40)
g = fbm(x * .7 + 3 * r, y * .7 + 3 * f, 60)
img = np.zeros((H, W, 3))
for c, w in (((.05, .07, .22), 1 - f * .5), ((.62, .12, .80), np.clip(q * 2.4 - .95, 0, 1) ** 1.4), ((.05, .55, .72), np.clip(r * 2.6 - 1.05, 0, 1) ** 1.3),
             ((1., .55, .38), np.clip(g * 3 - 1.65, 0, 1) ** 1.6), ((.9, .85, 1.), np.clip(f * 3.4 - 2.0, 0, 1) ** 2.2)):
    img += np.array(c) * w[..., None]
img *= (.45 + .95 * f)[..., None]
for _ in range(420):
    sx, sy, b = rng.integers(2, W - 2), rng.integers(2, H - 2), rng.random() ** 5
    img[sy, sx] += .35 + b
    if b > .5:
        img[sy - 1:sy + 2, sx - 1:sx + 2] += .35 * b
Image.fromarray((np.clip(1 - np.exp(-1.5 * img), 0, 1) * 255).astype("uint8")).save(os.path.join(OUT, "fondo.jpg"), quality=90)
