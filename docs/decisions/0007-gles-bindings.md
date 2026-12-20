# 0007 — Backend GLES2: glow 0.16.0 + khronos-egl 6.0.0 (dynamic)

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 3 precisa de EGL + OpenGL ES 2.0 (teto do alvo:
  Ironlake, OpenGL 2.1) sem quebrar o build no Debian 13 (Rust
  1.85.1) e sem linkar EGL em tempo de build — sem EGL/GPU, o
  backend deve falhar limpo e o software assumir.

## Decisão

- `glow 0.16.0` (sem dependências em Linux — só `log` opcional;
  edition 2021, sem `rust-version` declarado; verificado
  empiricamente com Rust 1.85.1, ver "Verificação" abaixo):
  bindings GL carregados por função (`from_loader_function`),
  com o `get_proc_address` do EGL. Só são chamadas funções do
  subconjunto ES 2.0 (programa, VBO, texturas 2D, `draw_arrays`,
  blend); o teste `shaders_are_es2_only` garante por inspeção
  que os shaders são GLSL ES 1.00 (sem `#version 300`, `layout(`,
  `texture(`). VAOs, `texStorage` e qualquer chamada GL3 são
  proibidos por revisão — não há guarda automática no código
  além dos testes de fonte.
- `khronos-egl 6.0.0`, feature `dynamic`: `libEGL.so.1` é
  carregada por **dlopen em runtime** (`DynamicInstance<EGL1_5>`).
  Sem libEGL no sistema, `GlesRenderer::new()` falha com
  `Error::Renderer` e o binário continua íntegro — nada aqui
  linka `-lEGL` em tempo de build. A feature `static`
  (pkg-config + link) foi rejeitada por esse motivo.
- Um único programa de shaders cobre sólido, gradiente, textura
  (atlas de glifos) e borda; cantos arredondados por SDF de caixa
  arredondada no fragment shader, com 1 px de AA. Quads agrupados
  por `(modo, textura)` num único VBO por quadro (ver
  `batch.rs`); texturas de imagem em cache por hash de conteúdo
  (cap 64, limpa tudo ao estourar); glifos num atlas de alfa
  512×512 com shelf packing (ver `atlas.rs`).
- Vsync: `eglSwapInterval(1)`; o compositor decide o resto.
- Dano parcial: `draw_damaged` recorta os quads ao dano e
  `present` usa `eglSwapBuffersWithDamageKHR` quando a extensão
  existe **e** a config foi criada com
  `EGL_SWAP_BEHAVIOR_PRESERVED_BIT`; sem isso, swap cheio. A
  origem dos retângulos de dano segue a convenção GL (canto
  inferior esquerdo — `y` invertido); **verificar no alvo**,
  pois a especificação é ambígua e implementações divergem.
- Sombra no GLES é aproximação por 4 camadas concêntricas com
  alfa decrescente, não blur real (o software faz box blur de
  3 passes). Diferença visual aceita na Fase 3; blur real por
  shader é Fase 8, depois de medir.
- `GlesRenderer::new()` cria pbuffer offscreen (para testes com
  Mesa/llvmpipe); `new_from_wayland(wl_display, wl_surface, …)`
  cria a superfície de janela via
  `eglCreatePlatformWindowSurface` + `EGL_PLATFORM_WAYLAND_KHR`
  (0x31D8 — o khronos-egl não exporta a constante; definida
  local com o valor da especificação Khronos). A função é
  `unsafe` (ponteiros Wayland válidos e vivos) e ponteiro nulo
  é erro, nunca UB.

## Alternativas avaliadas e rejeitadas

- FFI cru para libEGL/libGLESv2 (`extern "C"` manual): mais
  código `unsafe` próprio para manter, sem ganho — glow e
  khronos-egl já são essa FFI, revisada e testada.
- Crate `gl` (gl_generator): bindings gerados, peso parecido,
  mas o par glow + khronos-egl é o padrão do ecossistema
  (Smithay usa o mesmo par) e o `from_loader_function` casa
  direto com o `get_proc_address` do EGL.
- EGL via Smithay: o servidor EGL do Smithay é para o
  compositor (Fase 10), não para o cliente do shell; pesado
  demais para esta fase.
- glow 0.18.0: mais novo, MSRV não declarado e não verificado
  com 1.85.1 — 0.16.0 basta e está verificado.

## Verificação

- `cargo build` / `cargo test` / `cargo clippy -D warnings` /
  `cargo fmt --check` passam (ver `docs/STATUS.md`).
- Build com Rust **1.85.1** (o do Debian 13) passa — verificado
  com `cargo +1.85.1 build --workspace` (ver STATUS).
- Neste host (sem `/dev/dri`), `GlesRenderer::new()` falha com
  `Error::Renderer` citando EGL, sem pânico (teste
  `new_fails_cleanly_without_gpu`).

## Limites (honestos)

- **Nada do GLES foi provado desenhando**: sem GPU, sessão
  Wayland ou Niri neste host, nenhum quadro GLES foi apresentado.
  Compilação, linkagem, módulos puros (batch, atlas, shaders) e
  falha limpa estão provados; o resto só na ISO / hardware real.
- O `a_rect` do SDF usa o retângulo original pré-recorte
  (`sdf_rect` separado no `QuadSpec`), então o dano parcial não
  quebra cantos arredondados — mas isso também só será provado
  visualmente no alvo.
