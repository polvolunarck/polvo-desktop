# 0004 — Backends do renderizador

- Data: 2026-12-08
- Estado: aceita
- Contexto: o hardware alvo (i3 1ª geração, Ironlake, OpenGL 2.1)
  pode não ter aceleração confiável; o host de desenvolvimento não
  tem GPU nem EGL.
- Decisão:
  - Interface única: trait `Renderer` (`polvo-renderer`), cena como
    lista de comandos (`Scene`/`DrawCommand`).
  - Backend primário: **OpenGL ES 2.0** (Fase 3) — teto de recursos
    é ES 2.0 / GL 2.1; nada de GL3.
  - Backend de referência/fallback: **software** (framebuffer ARGB
    em RAM), implementado na Fase 1 e testado sem GPU.
  - Backend GLES2 existe na Fase 1 só como tipo que retorna
    `Unsupported` com a fase — nunca finge desenhar.
  - Texto (`cosmic-text`), ícones, gradientes, sombras e cantos
    arredondados entram nas fases 3-4, não na fundação.
- Motivo: dois backends desde o início evitam que o shell dependa de
  GPU; o software serve de teste e de fallback real no hardware alvo.
