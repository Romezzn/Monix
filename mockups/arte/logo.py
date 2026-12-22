"""Dibuja el logo de Monix: docs/logo.svg, docs/logo.png y src/monix.ico.
Usa Edge sin ventana para convertir el SVG en imágenes."""
import os, subprocess, sys, tempfile
from PIL import Image

RAIZ = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
EDGE = os.environ.get("EDGE", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")

# La superficie del líquido es la M: dos crestas y un valle.
M = "M0 372 C40 372 62 330 84 262 C104 200 118 152 152 152 C196 152 206 318 256 318 C306 318 316 152 360 152 C394 152 408 200 428 262 C450 330 472 372 512 372"
ATRAS = "M0 300 C60 300 70 214 128 214 C190 214 196 262 256 262 C316 262 322 188 388 188 C444 188 452 318 512 318"


def svg(small):
    """`small`: versión para 16-32 px, sin detalles que se emborronan."""
    line = 30 if small else 15
    burbujas = "" if small else "".join(
        f'<circle cx="{x}" cy="{y}" r="{r}" fill="#fff" fill-opacity=".16" stroke="#fff" stroke-opacity=".6" stroke-width="3"/>'
        for x, y, r in ((150, 268, 15), (182, 342, 9), (352, 250, 11), (376, 330, 17), (256, 402, 12)))
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" role="img" aria-label="Monix">
<defs>
<linearGradient id="n" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#26306B"/><stop offset="1" stop-color="#080B20"/></linearGradient>
<linearGradient id="l" x1="0" y1=".2" x2="1" y2=".8"><stop offset="0" stop-color="#35E6FF"/><stop offset=".5" stop-color="#5B62FF"/><stop offset="1" stop-color="#FF5CCB"/></linearGradient>
<linearGradient id="h" x1="0" y1="0" x2="0" y2="1"><stop offset=".25" stop-color="#060A2A" stop-opacity="0"/><stop offset="1" stop-color="#060A2A" stop-opacity=".32"/></linearGradient>
<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".34"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>
<linearGradient id="b" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".95"/><stop offset=".45" stop-color="#fff" stop-opacity=".25"/><stop offset="1" stop-color="#fff" stop-opacity=".7"/></linearGradient>
<clipPath id="c"><rect x="16" y="16" width="480" height="480" rx="116"/></clipPath>
</defs>
<g clip-path="url(#c)">
<rect width="512" height="512" fill="url(#n)"/>
{"" if small else f'<path d="{ATRAS} V512 H0 Z" fill="url(#l)" fill-opacity=".32"/>'}
<path d="{M} V512 H0 Z" fill="url(#l)"/>
<path d="{M} V512 H0 Z" fill="url(#h)"/>
{burbujas}
<path d="{M}" fill="none" stroke="#fff" stroke-width="{line}" stroke-linejoin="round" stroke-opacity=".95"/>
{"" if small else '<path d="M16 16 H496 V120 C400 74 120 74 16 150 Z" fill="url(#g)"/>'}
</g>
<rect x="{22 if small else 20}" y="{22 if small else 20}" width="{468 if small else 472}" height="{468 if small else 472}" rx="112" fill="none" stroke="url(#b)" stroke-width="{12 if small else 8}"/>
</svg>
'''


def render(code, tmp, n):
    page, out = os.path.join(tmp, "l.html"), os.path.join(tmp, f"{n}.png")
    open(page, "w", encoding="utf-8").write(f'<style>*{{margin:0}}svg{{width:1024px;height:1024px;display:block}}</style>{code}')
    subprocess.run([EDGE, "--headless=new", "--disable-gpu", f"--user-data-dir={tmp}/perfil", "--hide-scrollbars", "--default-background-color=00000000",
                    "--window-size=1024,1200", f"--screenshot={out}", "file:///" + page.replace("\\", "/")], check=True, capture_output=True, timeout=60)
    return Image.open(out).convert("RGBA").crop((0, 0, 1024, 1024))


with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
    grande, chico = render(svg(False), tmp, "g"), render(svg(True), tmp, "c")
size = lambda im, n: im.resize((n, n), Image.LANCZOS)
docs = os.path.join(RAIZ, "docs")
open(os.path.join(docs, "logo.svg"), "w", encoding="utf-8", newline="\n").write(svg(False))
size(grande, 512).save(os.path.join(docs, "logo.png"), optimize=True)
tams = [16, 20, 24, 32, 40, 48, 64, 128, 256]
imgs = [size(chico if n <= 40 else grande, n) for n in tams]
imgs[-1].save(os.path.join(RAIZ, "src", "monix.ico"), sizes=[(n, n) for n in tams], append_images=imgs[:-1])
size(grande, 64).save(os.path.join(RAIZ, "src", "monix.png"), optimize=True)
if len(sys.argv) > 1:  # hoja de prueba sobre claro y oscuro
    hoja = Image.new("RGB", (1180, 640), "#f3f3f3"); hoja.paste("#1c1c1c", (0, 320, 1180, 640))
    for y in (0, 320):
        x = 20
        for n in (256, 128, 64, 48, 32, 24, 16):
            im = size(chico if n <= 40 else grande, n); hoja.paste(im, (x, y + 30), im); x += n + 20
        x = 660
        for n in (32, 24, 16):
            im = size(chico, n).resize((n * 5, n * 5), Image.NEAREST); hoja.paste(im, (x, y + 30), im); x += n * 5 + 15
    hoja.save(sys.argv[1])
