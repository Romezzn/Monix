"""Renderiza los fondos de los temas (1024x600). Uso: python escenas.py <escena> [...]
Todo es procedural: no usa imágenes de terceros. Necesita numpy y Pillow."""
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

W, H, SS = 1024, 600, 2
OUT = Path(__file__).parent
rng = np.random.default_rng(7)
TAB = rng.random((64, 64, 64)).astype(np.float32)


def noise(x, y, z):
    xi, yi, zi = np.floor(x).astype(int), np.floor(y).astype(int), np.floor(z).astype(int)
    fx, fy, fz = x - xi, y - yi, z - zi
    fx, fy, fz = (f * f * (3 - 2 * f) for f in (fx, fy, fz))
    g = lambda a, b, c: TAB[(xi + a) & 63, (yi + b) & 63, (zi + c) & 63]
    a = (g(0, 0, 0) * (1 - fx) + g(1, 0, 0) * fx) * (1 - fy) + (g(0, 1, 0) * (1 - fx) + g(1, 1, 0) * fx) * fy
    b = (g(0, 0, 1) * (1 - fx) + g(1, 0, 1) * fx) * (1 - fy) + (g(0, 1, 1) * (1 - fx) + g(1, 1, 1) * fx) * fy
    return a * (1 - fz) + b * fz


def fbm(x, y, z=0.0, o=5):
    z = np.broadcast_to(np.asarray(z, dtype=np.float32), np.shape(x))
    s, a, t = 0, .5, 0
    for i in range(o):
        k = 2.03 ** i
        s = s + a * noise(x * k + 11 * i, y * k + 7 * i, z * k + 3 * i)
        t += a
        a *= .5
    return s / t


def grid(ss=SS):
    y, x = np.mgrid[0:H * ss, 0:W * ss].astype(np.float32)
    return (x + .5) / ss, (y + .5) / ss


rgb = lambda h: (np.array([int(h[i:i + 2], 16) for i in (1, 3, 5)], np.float32) / 255) ** 2.2
smooth = lambda a, b, v: (lambda t: t * t * (3 - 2 * t))(np.clip((v - a) / (b - a), 0, 1))
mix = lambda a, b, t: a * (1 - t[..., None]) + b * t[..., None]


def ramp(t, stops):
    t = np.clip(t, 0, 1)
    xs = [s[0] for s in stops]
    cs = np.array([rgb(s[1]) for s in stops])
    return np.stack([np.interp(t, xs, cs[:, i]) for i in range(3)], -1).astype(np.float32)


def blur(img, r):
    """Desenfoque gaussiano aproximado, en HDR (tres pasadas de caja)."""
    for _ in range(3):
        for ax in (0, 1):
            k = int(r) | 1
            pad = [(0, 0)] * img.ndim
            pad[ax] = (k // 2 + 1, k // 2)
            c = np.cumsum(np.pad(img, pad, mode="edge"), axis=ax, dtype=np.float64)
            n = img.shape[ax]
            img = ((np.take(c, range(k, k + n), ax) - np.take(c, range(0, n), ax)) / k).astype(np.float32)
    return img


def bloom(img, amt=.35, th=.7):
    hi = np.maximum(img - th, 0)
    return img + amt * (blur(hi, 9) + .7 * blur(hi, 41) + .5 * blur(hi, 121))


def save(img, name, exposure=1.0):
    img = 1 - np.exp(-np.maximum(img, 0) * exposure * 1.4)
    img = np.clip(img, 0, 1) ** (1 / 2.2)
    img = img + (rng.random(img.shape[:2]) - .5)[..., None] / 200  # evita bandas en los degradados
    im = Image.fromarray((np.clip(img, 0, 1) * 255 + .5).astype(np.uint8))
    im = im.resize((W, H), Image.LANCZOS)
    im.save(OUT / f"{name}.jpg", quality=90, subsampling=0)
    print(name, "ok")


def stars(img, n=900, seed=1, power=1.0):
    r = np.random.default_rng(seed)
    h, w = img.shape[:2]
    for _ in range(n):
        x, y = r.integers(4, w - 4), r.integers(4, h - 4)
        b = power * (.12 + 1.6 * r.random() ** 7)
        c = np.array([1, .86, .7]) if r.random() < .3 else np.array([.75, .86, 1])
        img[y:y + 2, x:x + 2] += b * c
        if b > .9 * power:
            for d in range(1, 12):
                f = b * .35 * (1 - d / 12) ** 3
                img[y, [x - min(d, x), min(x + d, w - 1)]] += f * c
                img[[y - min(d, y), min(y + d, h - 1)], x] += f * c
    return img


def nebula(x, y, cols, seed=0., scale=260, amt=.5):
    wx, wy = fbm(x / scale + seed, y / scale, 3.1 + seed), fbm(x / scale, y / scale + seed, 8.7)
    n = fbm(x / scale + 2.2 * wx, y / scale + 2.2 * wy, seed, 6)
    m = fbm(x / scale * .7 + 5 + wy, y / scale * .7, seed + 4, 4)
    return amt * (smooth(.42, .8, n)[..., None] * mix(rgb(cols[0]), rgb(cols[1]), smooth(.35, .65, m)))


def planet(img, x, y, cx, cy, r, shade, light, atmo=None, axis=0.0, glow=.6, fall=16.):
    """Esfera iluminada; shade(nx, ny, nz) devuelve color (y emisión opcional)."""
    l = np.array(light, np.float32)
    l /= np.linalg.norm(l)
    dx, dy = (x - cx) / r, (y - cy) / r
    d2 = dx * dx + dy * dy
    d = np.sqrt(d2)
    m = d < 1.02
    ys, xs = np.where(m)
    if len(ys):
        s = np.s_[ys.min():ys.max() + 1, xs.min():xs.max() + 1]
        X, Y = dx[s], dy[s]
        Z = np.sqrt(np.maximum(0, 1 - X * X - Y * Y))
        ca, sa = np.cos(axis), np.sin(axis)
        col = shade(X * ca + Y * sa, -X * sa + Y * ca, Z)
        em = 0
        if isinstance(col, tuple):
            col, em = col
        lam = X * l[0] + Y * l[1] + Z * l[2]
        dif = smooth(-.12, 1.0, lam) * 1.25
        out = col * dif[..., None] + em * smooth(.05, -.25, lam)[..., None] if not np.isscalar(em) else col * dif[..., None]
        if atmo is not None:
            rim = (1 - Z) ** 3 * smooth(-.3, .6, lam)
            out = out + rgb(atmo) * (rim * 1.5)[..., None]
        a = np.clip((1 - d[s]) * r * SS * .7 + .5, 0, 1)[..., None]
        img[s] = img[s] * (1 - a) + out * a
    if atmo is not None:
        side = smooth(-.7, .8, (dx * l[0] + dy * l[1]) / np.maximum(d, 1e-3))
        halo = np.where(d >= 1, np.exp(-(d - 1) * fall), 0) * side
        img += rgb(atmo) * (halo * glow)[..., None]
    return img


def bands(stops, freq, seed, turb=.35):
    def f(nx, ny, nz):
        w = fbm(nx * 2.2 + seed, ny * 7, nz * 2.2, 5) - .5
        t = ny * .5 + .5 + turb * .12 * w
        v = .5 + .5 * np.sin(t * freq + 5 * w) * (.55 + .45 * noise(t * 14 + seed, t * 0, t * 0))
        fine = fbm(nx * 3 + seed, ny * 38 + 5 * w, nz * 3, 4)
        return ramp(v * .75 + fine * .3, stops)
    return f


def rings(img, x, y, cx, cy, r, tilt, rot, cols, front, inner=1.3, outer=2.3, light=(-1, 0)):
    ca, sa = np.cos(rot), np.sin(rot)
    u = ((x - cx) * ca + (y - cy) * sa) / r
    v = (-(x - cx) * sa + (y - cy) * ca) / r / tilt
    rho = np.sqrt(u * u + v * v)
    t = (rho - inner) / (outer - inner)
    a = smooth(0, .03, t) * smooth(1, .97, t) * (.25 + .85 * noise(rho * 26, rho * 0, rho * 0)) * (.55 + .45 * noise(rho * 90, rho * 0 + 3, rho * 0))
    a *= 1 - .92 * np.exp(-((t - .66) / .022) ** 2)
    a *= (v > 0) if front else (v <= 0)
    sh = smooth(.86, 1.06, np.abs(u * light[1] - v * tilt * light[0]) + 9 * (u * light[0] + v * light[1] > 0))
    col = ramp(noise(rho * 11 + 2, rho * 0, rho * 0), cols) * (.25 + .95 * sh)[..., None]
    if front:
        sh = np.ones_like(sh)
        col = ramp(noise(rho * 11 + 2, rho * 0, rho * 0), cols) * 1.1
    a = np.clip(a, 0, 1)[..., None]
    img[:] = img * (1 - a * .92) + col * a * 1.15
    return img


def tierra_cerca(nx, ny, nz):
    """La misma Tierra vista desde la órbita baja: detalle más fino."""
    k = 3.4
    c, e = tierra(nx * k + 1.3, ny * k + .35, nz * k, 0.0)
    return c, e * 2.6


def tierra(nx, ny, nz, hielo=1.0):
    h = fbm(nx * 1.7 + 4.2, ny * 1.7 + 1.1, nz * 1.7 + 2.3, 7)
    land = smooth(.515, .53, h)
    c = mix(rgb("#0a2f66") * (1 + 0 * h[..., None]), ramp((h - .51) * 6 + .3 * fbm(nx * 9, ny * 9, nz * 9), [(0, "#3f6b35"), (.45, "#8a7a4b"), (1, "#b9a57e")]), land)
    c = mix(c, np.broadcast_to(rgb("#e8f1f7"), c.shape), smooth(.8, .9, np.abs(ny) + .1 * h) * hielo)
    w = fbm(nx * 3 + 1, ny * 5, nz * 3, 4)
    cl = smooth(.5, .72, fbm(nx * 3.2 + 2.2 * w, ny * 5.2 + 1.6 * w, nz * 3.2 + 6, 6))
    lights = land * smooth(.62, .8, noise(nx * 60, ny * 60, nz * 60)) * smooth(.45, .6, fbm(nx * 8, ny * 8, nz * 8, 3))
    return mix(c, np.broadcast_to(np.array([.95, .97, 1.], np.float32), c.shape), cl * .92), (rgb("#ffb45a") * (lights * (1 - cl) * 1.2)[..., None])


# ------------------------------------------------------------------ escenas

def agujero():
    """Trazado de rayos en una métrica de Schwarzschild (rs = 1)."""
    ss = 1.5
    w, h = int(W * ss), int(H * ss)
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    px, py = (xx - w / 2) / ss, (yy - h * .47) / ss
    inc, dist, foc = np.radians(8.5), 17.0, 760.0
    roll = np.radians(-9)
    px, py = px * np.cos(roll) - py * np.sin(roll), px * np.sin(roll) + py * np.cos(roll)
    cam = np.array([0, dist * np.sin(inc), -dist * np.cos(inc)], np.float32)
    f = -cam / dist
    rt = np.array([1, 0, 0], np.float32)
    up = np.cross(f, rt)
    d = f + (px / foc)[..., None] * rt - (py / foc)[..., None] * up * 1
    d /= np.linalg.norm(d, axis=-1, keepdims=True)
    p = np.broadcast_to(cam, d.shape).reshape(-1, 3).copy()
    v = d.reshape(-1, 3).astype(np.float32)
    n = len(p)
    h2 = (np.cross(p, v) ** 2).sum(-1)
    col, tr = np.zeros((n, 3), np.float32), np.ones(n, np.float32)
    live = np.arange(n)
    esc = np.zeros((n, 3), np.float32)
    rin, rout = 2.7, 9.5
    for _ in range(420):
        P, V = p[live], v[live]
        r2 = (P * P).sum(-1)
        r = np.sqrt(r2)
        dt = np.clip(.09 * r, .035, .6)[:, None]
        V2 = V - 1.5 * h2[live][:, None] * P / (r2 * r2 * r)[:, None] * dt
        Q = P + V2 * dt
        c = (P[:, 1] * Q[:, 1]) < 0
        if c.any():
            i = np.where(c)[0]
            t = (P[i, 1] / (P[i, 1] - Q[i, 1]))[:, None]
            X = P[i] + (Q[i] - P[i]) * t
            rr = np.hypot(X[:, 0], X[:, 2])
            ok = (rr > rin) & (rr < rout)
            i, X, rr = i[ok], X[ok], rr[ok]
            if len(i):
                an = np.arctan2(X[:, 2], X[:, 0]) + 5.5 / np.sqrt(rr)
                q = fbm(np.cos(an) * 2.4 + 9, np.sin(an) * 2.4 + 9, rr * 2.6, 5)
                fine = noise(np.cos(an) * 3 + 20, np.sin(an) * 3 + 20, rr * 15)
                dens = smooth(.3, .75, q) * (.45 + .75 * fine) * smooth(rin, rin + .5, rr) * smooth(rout, rout - 4.5, rr)
                vel = np.stack([-X[:, 2], 0 * rr, X[:, 0]], -1) / rr[:, None] / np.sqrt(np.maximum(2 * (rr - 1), 1.2))[:, None]
                dv = V2[i] / np.linalg.norm(V2[i], axis=-1, keepdims=True)
                dop = np.clip(1 / (1 + (vel * dv).sum(-1) * .85), .45, 2.2)
                temp = (rin / rr) ** .8 * dop
                cc = ramp(temp / 1.35, [(0, "#3a0a02"), (.25, "#b23a08"), (.5, "#ff8a2a"), (.75, "#ffd08a"), (1, "#fff6e6")])
                g = live[i]
                col[g] += tr[g][:, None] * cc * (dens * 3.4 * temp ** 1.5 * dop ** 1.6)[:, None]
                tr[g] *= 1 - np.clip(dens * .85, 0, .97)
        p[live], v[live] = Q, V2
        rq = np.sqrt((Q * Q).sum(-1))
        out = rq > 26
        esc[live[out]] = V2[out]
        live = live[(~out) & (rq > 1.02)]
        if not len(live):
            break
    e = esc / np.maximum(np.linalg.norm(esc, axis=-1, keepdims=True), 1e-6)
    sky = np.linalg.norm(esc, axis=-1) > 0
    neb = smooth(.5, .85, fbm(e[:, 0] * 3 + 5, e[:, 1] * 3 + 5, e[:, 2] * 3, 6))
    s = np.clip((noise(e[:, 0] * 170, e[:, 1] * 170, e[:, 2] * 170 + .5) - .955) / .045, 0, 1) ** 2
    col += (tr * sky)[:, None] * (neb[:, None] * rgb("#3a4a86") * .10 + s[:, None] * np.array([1, .95, .88]) * 1.5)
    img = bloom(col.reshape(h, w, 3), .55, .6)
    save(img, "agujero", 1.0)


def puente():
    x, y = grid()
    img = nebula(x, y, ("#1b3f8f", "#7a2f8a"), 2.5, 330, .22)
    stars(img, 1500, 4)
    # Sol asomando tras el limbo del planeta
    planet(img, x, y, 600, 1010, 720, tierra_cerca, (-.80, -.52, .16), "#4aa3ff", .0, 1.5, 58.)
    sx, sy = 156, 412 - 46
    d = np.hypot(x - sx, y - sy)
    img += rgb("#fff0d0") * (2.6 * np.exp(-(d / 11) ** 2) + .5 * np.exp(-d / 26) + .10 * np.exp(-d / 120))[..., None]
    img += rgb("#ffd9a0") * (.5 * np.exp(-np.abs(y - sy) / 1.6) * np.exp(-np.abs(x - sx) / 130))[..., None]
    planet(img, x, y, 842, 118, 46, lambda a, b, c: ramp(fbm(a * 3, b * 3, c * 3 + 5, 6), [(.25, "#4d4a48"), (.7, "#c9c3ba")]), (-.8, .25, .35))
    img = bloom(img, .4, .7)
    # Cabina
    m = Image.new("L", (W * SS, H * SS), 0)
    dr = ImageDraw.Draw(m)
    P = lambda pts: [(a * SS, b * SS) for a, b in pts]
    dr.polygon(P([(0, 0), (1024, 0), (1024, 20), (716, 14), (308, 14), (0, 20)]), 255)
    dr.polygon(P([(214, 0), (244, 0), (92, 440), (40, 440)]), 255)
    dr.polygon(P([(810, 0), (780, 0), (932, 440), (984, 440)]), 255)
    dr.polygon(P([(0, 420), (196, 432), (300, 410), (724, 410), (828, 432), (1024, 420), (1024, 600), (0, 600)]), 255)
    M = np.asarray(m, np.float32) / 255
    soft = blur(M, 9)
    gy, gx = np.gradient(soft)
    edge = np.clip(-(gx * .55 + gy * 1.0) * 26, 0, 1.0) ** 1.6 * M
    met = .003 + .004 * fbm(x / 3, y / 60, 2.) + .007 * smooth(600, 410, y)
    hull = met[..., None] * np.array([.8, .95, 1.2]) + edge[..., None] * rgb("#8cc4ff") * .5
    hull += (np.exp(-np.abs(y - 420) / 26) * np.exp(-((x - 330) / 420) ** 2))[..., None] * rgb("#5f9fe0") * .07
    img = mix(img, hull.astype(np.float32), M)
    # Huecos de las tres pantallas
    s = Image.new("L", (W * SS, H * SS), 0)
    dr = ImageDraw.Draw(s)
    for a, b in ((28, 316), (340, 684), (708, 996)):
        dr.rounded_rectangle([a * SS, 448 * SS, b * SS, 584 * SS], 10 * SS, fill=255)
    S = np.asarray(s, np.float32) / 255
    ring = np.clip(blur(S, 5) * 4 * (1 - S), 0, 1)
    img = mix(img, np.broadcast_to(rgb("#04121c"), img.shape) * (1 + 1.6 * smooth(584, 448, y))[..., None], S)
    img += ring[..., None] * rgb("#2f7fa8") * .35
    save(img, "puente")


def ciudad():
    x, y = grid()
    hz = 446.
    img = ramp(y / hz, [(0, "#050716"), (.45, "#1a1246"), (.78, "#6a1f6e"), (1, "#ff6f61")]) * .8
    cl = smooth(.46, .8, fbm(x / 230, y / 46, 1.3, 6)) * smooth(40, 330, y)
    img += cl[..., None] * ramp(y / hz, [(0, "#1a1a50"), (.6, "#a02f80"), (1, "#ff9a70")]) * .55
    st = np.zeros_like(img)
    stars(st, 700, 9)
    img += st * (smooth(300, 40, y) * (1 - cl))[..., None]
    # Luna gigante tras la ciudad
    planet(img, x, y, 512, 300, 172, lambda a, b, c: ramp(fbm(a * 2.4 + 3, b * 2.4, c * 2.4, 7), [(.25, "#8d4a7c"), (.5, "#e79a94"), (.75, "#ffe3c4")]) * 1.15, (-.25, -.45, .9), "#ff9ac0", 0, .5)
    img = mix(img, ramp(y / hz, [(0, "#1a1246"), (.7, "#8a2a74"), (1, "#ff7a66")]) * .85, smooth(300, 460, y) * .75)
    r = np.random.default_rng(12)
    for layer, (col, lo, hi, wmin, wmax, lit) in enumerate((("#56205f", 90, 190, 16, 42, .0), ("#2a1244", 60, 150, 18, 46, .10), ("#10091f", 30, 96, 20, 52, .2))):
        pos = -10
        while pos < W:
            w = r.integers(wmin, wmax)
            hgt = r.integers(lo, hi) * (.65 + .5 * abs(pos + w / 2 - 512) / 512)
            top = hz - hgt
            m = (x >= pos) & (x < pos + w) & (y >= top) & (y < hz)
            img[m] = rgb(col) * (.7 + .5 * ((y[m] - top) / hgt))[..., None]
            if r.random() < .4:
                img[(np.abs(x - pos - w / 2) < .8) & (y >= top - r.integers(10, 34)) & (y < top)] = rgb(col)
            if lit:
                cx, cy = ((x[m] - pos) // 4).astype(int), ((y[m] - top) // 5).astype(int)
                on = (np.sin(cx * 12.9 + cy * 78.2 + pos) * 43758.5) % 1 < lit
                on &= ((x[m] - pos) % 4 > 1.4) & ((y[m] - top) % 5 > 2)
                v = img[m]
                v[on] = rgb("#ffc27a" if r.random() < .6 else "#7fe0ff") * .8
                img[m] = v
            pos += w + r.integers(-4, 8)
    # Agua: reflejo con ondas
    k = int(hz * SS)
    hh = H * SS - k
    src = img[:k].copy()
    for j in range(hh):
        dep = j / hh
        jj = max(0, k - 1 - int(j * 1.7))
        off = (np.sin(j * .55 / (1 + dep * 3)) * 3 + np.sin(j * .17) * 5) * (.3 + dep * 2)
        img[k + j] = np.roll(src[jj], int(off), 0) * (.55 - .38 * dep) * np.array([.62, .7, 1.0])
    rip = fbm(x / 60, y / 3.2, 4., 4)
    img[k:] *= (.55 + .9 * rip[k:])[..., None]
    img[k - 2:k + 1] += rgb("#ff9a80") * .5
    save(bloom(img, .4, .75), "ciudad")


def magma():
    x, y = grid()
    wx = x + 34 * (fbm(x / 70, y / 70, 1., 5) - .5) + 60 * (fbm(x / 210, y / 210, 5., 3) - .5)
    wy = y + 34 * (fbm(x / 70, y / 70, 9., 5) - .5) + 60 * (fbm(x / 210, y / 210, 13., 3) - .5)
    # Cada placa de roca es un panel de datos
    seeds = [(215, 190), (650, 120), (650, 330), (215, 530), (520, 530), (880, 120), (880, 330), (840, 530)]

    def cell(px, py, pts, sy=1.0):
        a = np.full(px.shape, 1e9, np.float32)
        b = a.copy()
        ia = np.zeros(px.shape, int)
        for i, (u, v) in enumerate(pts):
            d = np.hypot(px - u, (py - v) * sy)
            n = d < a
            b = np.where(n, a, np.minimum(b, d))
            ia = np.where(n, i, ia)
            a = np.where(n, d, a)
        return (b - a) / 2, ia
    d, idx = cell(wx, wy, seeds, 1.12)
    r = np.random.default_rng(3)
    small = [(u * 78 + r.uniform(-30, 30), v * 74 + r.uniform(-30, 30)) for u in range(-1, 15) for v in range(-1, 10)]
    d2, _ = cell(wx + 20 * (fbm(x / 24, y / 24, 3.) - .5), wy + 20 * (fbm(x / 24, y / 24, 6.) - .5), small)
    # Altura de la roca y luz rasante
    hgt = 9 * smooth(0, 30, d) + 2.6 * fbm(x / 26, y / 26, 2., 6) + 1.3 * smooth(0, 3.5, d2)
    gy, gx = np.gradient(blur(hgt, 3) * SS)
    lit = np.clip(.42 - gx * .75 - gy * .95, 0, 2)
    rock = lit[..., None] * mix(rgb("#1d1a1b"), rgb("#4a3d3a"), fbm(x / 40, y / 40, 7.)) * .85
    heat = .55 + .9 * fbm(x / 150, y / 150, 21., 3)
    w = 5.5 + 6 * fbm(x / 50, y / 50, 15., 3)
    core = smooth(w, w * .15, d)
    flow = fbm(wx / 16, wy / 16, 30., 5)
    lava = ramp(core * .72 + flow * .42, [(0, "#4a0500"), (.35, "#d62a00"), (.62, "#ff8412"), (.85, "#ffd35a"), (1, "#fff6cf")])
    img = rock + rgb("#ff4a0a") * (np.exp(-np.maximum(d - w * .6, 0) / 15) * .50 * heat)[..., None]
    hair = smooth(1.7, .2, d2) * smooth(62, 16, d) * smooth(.35, .6, fbm(x / 60, y / 60, 41.))
    img += (hair * 1.5)[..., None] * rgb("#ff5a10")
    img = mix(img, lava * (1.5 + 1.5 * core)[..., None], smooth(w * 1.05, w * .8, d))
    for _ in range(260):
        ex, ey, s = r.uniform(0, W), r.uniform(0, H), r.uniform(.5, 1.5)
        a, b = int(ex * SS), int(ey * SS)
        q = int(s * SS)
        img[b:b + q, a:a + q] += rgb("#ffa040") * r.uniform(.3, 2)
    save(bloom(img, .42, .55), "magma")


def reactor():
    x, y = grid()
    cx, cy = 300, 300
    dx, dy = x - cx, y - cy
    r, a = np.hypot(dx, dy), np.degrees(np.arctan2(dy, dx)) % 360
    brush = .5 + .5 * fbm(x / 260, y / 1.6, 2., 3)
    img = brush[..., None] * rgb("#1b2026") * (.42 + .4 * smooth(600, 0, y))[..., None]
    for gx in range(0, 1100, 128):  # juntas de las planchas
        img *= (1 - .55 * np.exp(-((x - gx - 60) / 1.2) ** 2))[..., None]
    cy_ = rgb("#35d6ff")
    hot = rgb("#d9fbff")
    ang = np.radians(a)
    aniso = .35 + .65 * np.abs(np.cos(ang * 2 + .7)) ** 3
    ring = lambda a0, a1, s=1.2: smooth(a0 - s, a0 + s, r) * smooth(a1 + s, a1 - s, r)
    def metal(i, a0, a1, k=1.0):
        m = ring(a0, a1)
        t = (r - a0) / (a1 - a0)
        bev = .55 + .9 * np.exp(-((t - .15) / .1) ** 2) - .35 * smooth(.6, 1, t)
        c = rgb("#8896a2") * (k * aniso * bev * (.8 + .4 * noise(r * 1.7, r * 0, r * 0)))[..., None]
        return mix(i, c.astype(np.float32), m)
    img = mix(img, np.broadcast_to(rgb("#04080c"), img.shape), smooth(292, 288, r))
    img = metal(img, 268, 288, .62)
    for k in range(20):  # tornillos
        q = np.radians(k * 18 + 9)
        b = np.hypot(dx - 278 * np.cos(q), dy - 278 * np.sin(q))
        img = mix(img, np.broadcast_to(rgb("#10161b"), img.shape), smooth(4.6, 3.6, b))
        img += (np.exp(-((b - 4.6) / .8) ** 2) * .12)[..., None]
    img = metal(img, 226, 238, .5)
    # Bobinas
    n = 12
    s = (a + 15) % (360 / n) - 15
    arc = np.abs(s) * np.pi / 180 * r
    coil = ring(168, 222) * smooth(38, 36.5, arc)
    wind = .5 + .5 * np.sin((r - 168) * 1.05)
    img = mix(img, (rgb("#7a4a22") * (.25 + .9 * wind ** 2)[..., None] * (.5 + .7 * np.cos(np.clip(arc / 38, 0, 1) * 1.4))[..., None]).astype(np.float32), coil)
    gap = ring(166, 224) * smooth(39, 41, arc)
    img += (gap * (.10 + 1.5 * np.exp(-((r - 166) / 20) ** 2)))[..., None] * cy_ * 1.6
    img = metal(img, 152, 166, .7)
    core = np.exp(-((r - 134) / 5.5) ** 2)
    img = mix(img, np.broadcast_to(rgb("#020b12"), img.shape), smooth(152, 150, r))
    img += core[..., None] * hot * 3.4 + (np.exp(-np.abs(r - 134) / 13))[..., None] * cy_ * 1.1
    spark = smooth(.55, .8, fbm(np.cos(ang) * 6 + 9, np.sin(ang) * 6 + 9, r / 9, 4)) * np.exp(-((r - 134) / 16) ** 2)
    img += spark[..., None] * hot * 1.6
    img += (smooth(128, 30, r) * .012)[..., None] * cy_
    img += (np.exp(-r / 190) * .05)[..., None] * cy_
    # Conductos hacia los indicadores de la derecha
    for yy in (92, 196, 300, 404, 508):
        x0 = cx + np.sqrt(max(0, 290 ** 2 - (yy - cy) ** 2))
        on = smooth(x0 - 2, x0 + 4, x) * smooth(1000, 996, x)
        v = y - yy
        pipe = np.sqrt(np.clip(1 - (v / 15) ** 2, 0, 1)) * on
        img = mix(img, (rgb("#6d7b86") * (.10 + .5 * np.exp(-((v + 7) / 3) ** 2))[..., None]).astype(np.float32), (np.abs(v) < 15) * on)
        slot = smooth(9, 8, np.abs(v)) * smooth(626, 628, x) * smooth(988, 986, x)
        img = mix(img, np.broadcast_to(rgb("#02070b"), img.shape), slot)
        run = np.exp(-(v / 2.4) ** 2) * smooth(x0, x0 + 6, x) * smooth(630, 616, x)
        img += run[..., None] * hot * 1.5 + (np.exp(-np.abs(v) / 7) * smooth(x0, x0 + 6, x) * smooth(630, 616, x))[..., None] * cy_ * .5
        img *= (1 - .45 * np.exp(-((v - 24) / 9) ** 2) * on)[..., None]
    save(bloom(img, .5, .6), "reactor")


PLAN = {"tierra": (430, 168, 50), "marte": (548, 452, 31), "jupiter": (712, 196, 88), "saturno": (846, 452, 50)}


def jupiter(a, b, c):
    col = bands([(0, "#6b3218"), (.35, "#b87a4c"), (.62, "#dcbd94"), (1, "#efdcbc")], 40, 3., .8)(a, b, c)
    q = ((a + .30) / .19) ** 2 + ((b - .36) / .095) ** 2 + .5 * (fbm(a * 9, b * 14, c * 9, 4) - .5)
    col = mix(col, np.broadcast_to(rgb("#f0dcc0"), col.shape), smooth(1.9, 1.3, q) * .6)
    return mix(col, np.broadcast_to(rgb("#b8452a"), col.shape), smooth(1.1, .7, q) * .9) * .8


def solar():
    x, y = grid()
    img = nebula(x, y, ("#14307a", "#5b2a78"), 7.3, 380, .20)
    img += nebula(x, y, ("#7a3a1a", "#2a4a8a"), 1.9, 240, .07)
    stars(img, 1700, 21)
    sx, sy, R = -70, 300, 300
    # Órbitas en perspectiva, más tenues cuanto más lejos
    for px, py in [(p[0], p[1]) for p in PLAN.values()] + [(330, 420), (1010, 300)]:
        rx = np.hypot(px - sx, (py - sy) / .5)
        e = np.hypot(x - sx, (y - sy) / .5)
        g = np.hypot((x - sx) / np.maximum(e, 1), (y - sy) / .25 / np.maximum(e, 1))
        img += rgb("#9fc0ff") * (np.exp(-(((e - rx) / g) / .75) ** 2) * .20)[..., None]
    # Corona y protuberancias
    dx, dy = x - sx, y - sy
    r = np.hypot(dx, dy)
    ang = np.arctan2(dy, dx)
    ray = fbm(np.cos(ang) * 5 + 9, np.sin(ang) * 5 + 9, r / 260, 5)
    d = np.maximum(r - R, 0)
    img += rgb("#ff7a1a") * (np.exp(-d / 26) * .95 + np.exp(-d / (30 + 170 * ray ** 2)) * .42)[..., None]
    img += rgb("#ffb050") * (np.exp(-d / 9) * 1.2)[..., None]
    pro = smooth(.56, .78, fbm(np.cos(ang) * 11 + 3, np.sin(ang) * 11 + 3, r / 34, 5)) * np.exp(-d / 17) * (r > R)
    img += rgb("#ff5a14") * (pro * 3)[..., None]
    for q, sz in ((-.62, 34), (.44, 46), (.08, 22)):  # arcos de plasma
        ax, ay = sx + (R - 2) * np.cos(q), sy + (R - 2) * np.sin(q)
        rr = np.hypot(x - ax, y - ay) + 7 * (fbm(x / 14, y / 14, 3.) - .5)
        img += rgb("#ff7a28") * (np.exp(-((rr - sz) / 2.6) ** 2) * (r > R - 4) * 1.7)[..., None]
    m = r < R
    Z = np.sqrt(np.maximum(0, 1 - (r / R) ** 2))
    u, v = dx / R, dy / R
    w1 = fbm(u * 5 + 2, v * 5, Z * 5, 4)
    g = fbm(u * 15 + 5 * w1, v * 15 + 5 * w1, Z * 15, 6)
    cells = 1 - np.abs(2 * fbm(u * 34, v * 34, Z * 34 + 5, 4) - 1)
    spots = smooth(.30, .22, fbm(u * 3.2 + 7, v * 4.2 + 1, Z * 3.2, 5))
    t = g * .75 + cells * .35 - .5 * (1 - Z) ** 2 - spots * .5
    sun = ramp(t, [(.1, "#5a0f00"), (.35, "#d24300"), (.55, "#ff8a14"), (.75, "#ffc548"), (1, "#fff3c0")]) * 1.7
    al = np.clip((R - r) * SS * .6 + .5, 0, 1)
    img = mix(img, sun, al)
    L = lambda n: (sx - PLAN[n][0], sy - PLAN[n][1], 300)
    roca = lambda st, k, s: (lambda a, b, c: ramp(fbm(a * k + s, b * k, c * k, 7), st))
    planet(img, x, y, 330, 420, 13, roca([(.2, "#54483f"), (.8, "#c4b19c")], 3, 1.), (sx - 330, sy - 420, 220))
    planet(img, x, y, *PLAN["tierra"], tierra, L("tierra"), "#5fb0ff", .35, .8)
    planet(img, x, y, 505, 122, 9, roca([(.2, "#77736e"), (.8, "#d8d4cc")], 3, 2.), (sx - 505, sy - 122, 300))
    planet(img, x, y, *PLAN["marte"], roca([(.25, "#4f1c0e"), (.5, "#b4502a"), (.78, "#eab183")], 2.3, 6.), L("marte"), "#ff9a6a", 0, .25)
    planet(img, x, y, *PLAN["jupiter"], jupiter, L("jupiter"), "#ffdcb0", .06, .2)
    s = PLAN["saturno"]
    rc = [(0, "#8a7350"), (.5, "#d9c193"), (1, "#fff0cf")]
    rings(img, x, y, *s, .30, -.30, rc, False)
    planet(img, x, y, *s, bands([(0, "#a07a44"), (.5, "#dcbc80"), (1, "#fff0c8")], 26, 9., .3), L("saturno"), "#ffe2a8", -.30, .2)
    rings(img, x, y, *s, .30, -.30, rc, True)
    save(bloom(img, .42, .75), "solar")


def carta():
    x, y = grid()
    img = nebula(x, y, ("#1d3f9a", "#6a2f86"), 4.4, 330, .34) + nebula(x, y, ("#8a5a1e", "#1c5a7a"), 11.7, 210, .12)
    stars(img, 2300, 33, .8)
    d = np.hypot(x - 512, y - 300)
    img += rgb("#e6c079") * (np.exp(-np.abs(d - 284) / 14) * .10)[..., None]
    save(bloom(img, .4, .7), "carta")


def aguja(name, r_orbit, size, shade, atmo=None, ring=None):
    """Planeta en lo alto de una imagen cuadrada: gira como aguja y siempre mira al centro."""
    r = r_orbit + 20
    n = 2 * r * 4
    k = 4.0
    y, x = np.mgrid[0:int(60 * k), 0:int(80 * k)].astype(np.float32)
    x, y = (x + .5) / k, (y + .5) / k
    out = []
    for bg in (0., 1.):  # sobre negro y sobre blanco: de ahí sale la transparencia
        img = np.full((*x.shape, 3), bg, np.float32)
        if ring:
            rings(img, x, y, 40, 20, size, .3, -.25, ring, False)
        planet(img, x, y, 40, 20, size, shade, (0, .85, .5), atmo, glow=0)
        if ring:
            rings(img, x, y, 40, 20, size, .3, -.25, ring, True)
        out.append(img)
    a = np.clip(1 - (out[1] - out[0]).mean(-1), 0, 1)
    c = np.where(a[..., None] > .01, out[0] / np.maximum(a, .01)[..., None], 0)
    c = np.clip(1 - np.exp(-c * 2.2), 0, 1) ** (1 / 2.2)
    im = Image.fromarray((np.dstack([c, a]) * 255 + .5).astype(np.uint8), "RGBA").resize((80, 60), Image.LANCZOS)
    full = Image.new("RGBA", (2 * r, 2 * r))
    full.paste(im, (r - 40, 0))
    full.save(OUT / f"{name}.png")


def agujas():
    aguja("marte", 236, 14, lambda a, b, c: ramp(fbm(a * 2 + 6, b * 2, c * 2, 5), [(.25, "#7a2c14"), (.5, "#d0653a"), (.78, "#ffc79a")]), "#ff9a6a")
    aguja("tierra", 200, 14, tierra, "#5fb0ff")
    aguja("neptuno", 164, 12, bands([(0, "#3f2f8a"), (.5, "#8a6ae0"), (1, "#d8c4ff")], 20, 5., .4), "#b79aff")
    rc = [(0, "#6f9a78"), (.5, "#a9d9b5"), (1, "#e0ffe8")]
    aguja("saturno", 128, 9, bands([(0, "#5a9a6c"), (.5, "#9fe0b0"), (1, "#e4ffea")], 22, 9., .3), None, rc)
    for name, pts in (("der", [(0, 0), (56, 40), (0, 80)]), ("izq", [(56, 0), (0, 40), (56, 80)])):
        im = Image.new("RGBA", (56, 80))
        ImageDraw.Draw(im).polygon(pts, fill="#7fe9ff")
        im.resize((14, 20), Image.LANCZOS).save(OUT / f"{name}.png")


if __name__ == "__main__":
    for name in sys.argv[1:]:
        globals()[name]()
