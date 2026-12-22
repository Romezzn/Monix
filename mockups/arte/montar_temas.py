"""Monta los temas: node construir.mjs -> fondo con Edge -> ../../themes/<tema>. Uso: python montar_temas.py <carpeta de trabajo> [tema...]"""
import shutil, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from PIL import Image

EDGE = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
here, work = Path(__file__).parent, Path(sys.argv[1]).resolve()
themes = here.parent.parent / "themes"
work.mkdir(parents=True, exist_ok=True)
for p in here.glob("*.jpg"):
    shutil.copy(p, work)
subprocess.run(["node", str(here / "construir.mjs"), str(work)], check=True)
EXTRA = {"puente-de-mando": ["der.png", "izq.png"], "carta-celeste": ["marte.png", "tierra.png", "neptuno.png", "saturno.png"]}


def build(d):
    shot = d / "fondo_edge.png"
    subprocess.run([EDGE, "--headless=new", "--disable-gpu", f"--user-data-dir={d / 'edge'}", "--window-size=1024,600", "--hide-scrollbars",
                    f"--screenshot={shot}", (d / "fondo.html").as_uri()], check=True, timeout=60, capture_output=True)
    out = themes / d.name
    out.mkdir(exist_ok=True)
    im = Image.open(shot).convert("RGB")
    if "fondo.jpg" in (d / "theme.json").read_text(encoding="utf-8"):
        im.save(out / "fondo.jpg", quality=95, subsampling=0)
    else:
        im.save(out / "fondo.png", optimize=True)
    shutil.copy(d / "theme.json", out)
    for f in EXTRA.get(d.name, []):
        shutil.copy(here / f, out)


todo = [d for d in sorted(work.iterdir()) if (d / "theme.json").exists() and (len(sys.argv) < 3 or d.name in sys.argv[2:])]
with ThreadPoolExecutor(5) as ex:
    list(ex.map(build, todo))
print(len(todo), "temas montados")
