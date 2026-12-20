#!/usr/bin/env python3
"""Gera PolvoClock.ttf: subset só-dígitos da Noto Sans Condensed Black.

A tela de bloqueio do compositor (ADR 0052) desenha HH:MM:SS com a
mesma fonte do mock aprovado na Fase 35 (Noto Sans Condensed Black,
condensada pesada), mas a fonte inteira tem ~527 KB e o relógio só
precisa de 0-9. Este script recorta os dígitos, apaga hinting/layout
e renomeia a família para "Polvo Clock" (a OFL 1.1 não deixa
versão modificada usar o nome original). Resultado: poucos KB.

Uso: python3 make-clock-font.py [origem.ttf] [destino.ttf]
Padrão: /usr/share/fonts/truetype/noto/NotoSans-CondensedBlack.ttf
(pacote fonts-noto-core do Debian) -> PolvoClock.ttf ao lado.
Licença: SIL OFL 1.1, texto em LICENSE-OFL.txt ao lado.
"""
import base64
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

src = sys.argv[1] if len(sys.argv) > 1 else (
    "/usr/share/fonts/truetype/noto/NotoSans-CondensedBlack.ttf")
dst = sys.argv[2] if len(sys.argv) > 2 else str(
    Path(__file__).with_name("PolvoClock.ttf"))

font = TTFont(src)
opts = subset.Options()
opts.layout_features = []
opts.hinting = False
opts.name_IDs = ["*"]
opts.notdef_outline = True
opts.recalc_bounds = True
sub = subset.Subsetter(options=opts)
sub.populate(text="0123456789")
sub.subset(font)

# Renomeia a família (OFL: modificado não usa o nome original).
names = {
    1: "Polvo Clock",          # família
    2: "Black",                # subfamília
    3: "Polvo Clock Black",    # id único
    4: "Polvo Clock Black",    # nome completo
    6: "PolvoClock-Black",     # PostScript
    16: "Polvo Clock",         # família tipográfica
    17: "Black",               # subfamília tipográfica
}
for record in font["name"].names:
    if record.nameID in names:
        record.string = names[record.nameID].encode(
            "utf-16-be" if record.platformID == 3 else "latin-1")
font["name"].setName(
    "Subset (digitos) da Noto Sans Condensed Black, SIL OFL 1.1. "
    "Ver LICENSE-OFL.txt.", 5, 3, 1, 0x409)

font.save(dst)
print(f"{dst}: {Path(dst).stat().st_size} bytes")
# O .b64 é a forma versionada (texto): o push de snapshot do
# GitHub só aceita UTF-8, e o build.rs do compositor decodifica
# e embute a fonte no binário (ADR 0052).
b64_path = dst + ".b64"
Path(b64_path).write_bytes(base64.encodebytes(Path(dst).read_bytes()))
print(f"{b64_path}: {Path(b64_path).stat().st_size} bytes")
