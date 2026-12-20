#!/usr/bin/env python3
"""Gera os subsets da Inter embutidos no polvo-text.

O tema do Polvo Desktop usa Inter 400/500/600 (mockup do
usuário). A face completa tem ~410 KB cada; o subset latino
(básico + Latin-1 + pontuação comum) fica em ~45 KB por peso.
Os .b64 versionados vivem em `crates/polvo-text/assets/` (texto,
porque o push de snapshot do GitHub só aceita UTF-8 — mesmo
motivo do PolvoClock) e o `polvo-text` decodifica em runtime.

Origem: Inter 4.1 (https://github.com/rsms/inter/releases),
`extras/ttf/Inter-{Regular,Medium,SemiBold}.ttf`.
Licença: SIL OFL 1.1, sem nome reservado declarado; o texto vai
junto em `crates/polvo-text/assets/LICENSE-Inter.txt` e o nome
da família continua "Inter" (subset sem renomear).

Uso: python3 make-inter-subset.py <dir-com-ttfs>
"""
import base64
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

src_dir = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
dst_dir = Path(__file__).resolve().parents[2] / "crates/polvo-text/assets"
unicodes = (
    list(range(0x20, 0x7F))
    + list(range(0xA0, 0x100))
    + [0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2026,
       0x2022, 0x2190, 0x2191, 0x2192, 0x2193, 0x20AC, 0x2713]
)
for name in ["Regular", "Medium", "SemiBold"]:
    font = TTFont(src_dir / f"Inter-{name}.ttf")
    opts = subset.Options()
    opts.layout_features = ["kern", "liga", "ccmp", "locl"]
    opts.hinting = True  # hinting leve da original, mantido
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.recalc_bounds = True
    sub = subset.Subsetter(options=opts)
    sub.populate(unicodes=unicodes)
    sub.subset(font)
    dst = dst_dir / f"Inter-{name}.ttf"
    font.save(dst)
    data = dst.read_bytes()
    dst.unlink()
    (dst_dir / f"Inter-{name}.ttf.b64").write_text(
        base64.encodebytes(data).decode())
    print(f"Inter-{name}: {len(data)} bytes")
