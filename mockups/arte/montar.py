"""Mete los fondos en la plantilla: temas.src.html + *.jpg -> ../temas.html"""
import base64
from pathlib import Path
d = Path(__file__).parent
img = ",".join(f'{p.stem}:"data:image/jpeg;base64,{base64.b64encode(p.read_bytes()).decode()}"' for p in sorted(d.glob("*.jpg")))
(d.parent / "temas.html").write_text((d / "temas.src.html").read_text(encoding="utf-8").replace("/*IMG*/", img), encoding="utf-8")
