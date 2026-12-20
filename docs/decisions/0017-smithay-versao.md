# 0017 — Smithay 0.7.0 para o compositor próprio (Fase 10)

- Data: 2026-12-09
- Estado: aceita
- Contexto: a Fase 10 prepara o compositor próprio (2ª geração,
  ver ADR 0003: Niri primeiro, Smithay depois). É preciso escolher
  a versão do Smithay que compile com o Rust 1.85.1 do Debian 13
  (alvo) e com a edition 2021 do workspace, sem subir o MSRV.

## Verificação feita (2026-12-09, neste host)

Versões conferidas no `Cargo.toml` de cada `.crate` baixado de
`static.crates.io` (a API JSON do crates.io devolve 403 via proxy;
o download direto do `.crate` funciona):

| Versão | Publicada | edition | rust-version |
|---|---|---|---|
| 0.7.0 | 2025-06-24 (tag mais nova do repo) | 2021 | **1.80.1** |
| 0.6.0 | 2025-04-29 | 2021 | 1.80.1 |
| 0.5.1 | — | 2021 | 1.80.1 |
| 0.4.4 | — | 2021 | 1.80.1 |

A 0.7.0 é a release mais nova no crates.io e a sua
`rust-version = "1.80.1"` cabe no Rust 1.85.1 do Debian 13 e no
MSRV 1.75 do workspace (o MSRV do workspace **não** sobe: 1.80.1
é exigência da dependência, não do nosso código; o build com
1.85.1 é o que vale para o alvo).

Atenção: o `master` do Smithay subiu o MSRV para 1.87
(commit "cargo: bump MSRV to 1.87", 2026-07-06, conferido no
histórico público) — por isso NÃO se usa dependência por git
nesta fase. A 0.7.0 é release cortada, estável para pinar.

## Decisão

`smithay =0.7.0` (pin com `=`), `default-features = false`, com
as features mínimas para a base:

- `backend_drm` (drm 0.14 + drm-ffi 0.9 — KMS via libdrm)
- `backend_gbm` (gbm 0.18 — alocação de buffers; inclui
  `backend_drm`; o `build.rs` do Smithay sonda `gbm` por
  pkg-config para `gbm_bo_get_fd_for_plane` e
  `gbm_bo_create_with_modifiers2` — por isso o sysroot precisa
  de `gbm.pc`, ver abaixo)
- `backend_libinput` (input 0.9 — libinput 1.19+)
- `backend_udev` (udev 0.9 — enumeração de GPUs por seat)
- `backend_session_libseat` (libseat 0.2.3 — sessão; inclui
  `backend_session`)
- `backend_egl` (libloading — EGL por dlopen, sem linkar libEGL)
- `renderer_gl` (GlesRenderer do Smithay — base do desenho
  futuro; inclui `backend_egl`)
- `wayland_frontend` (wayland-server 0.31.9, wayland-protocols
  0.32.8, wayland-protocols-wlr 0.3.8, wayland-protocols-misc
  0.3.8 — o servidor Wayland do compositor)
- `desktop` (marcador: utilidades de desktop do Smithay)

Fora, de propósito, nesta fase:

- `backend_winit` (janela aninhada para teste sem GPU — útil
  na Fase 11, quando houver um loop de eventos; sem display
  neste host, não prova nada agora e puxa winit +
  wayland-client)
- `backend_x11` (compositor aninhado em X11 — sem X aqui)
- `backend_vulkan`, `renderer_pixman`, `renderer_multi`,
  `renderer_glow` (renderizadores alternativos — a decisão de
  renderer da 2ª geração é fase futura; o GLES do Smithay
  basta como base)
- `xwayland` (o plano de integração está em
  `polvo-compositor::xwayland` e na ADR 0018; a feature só
  entra quando o loop com `DisplayHandle` existir, pois
  `XWayland::spawn` exige um display Wayland rodando)

## Compatibilidade com o que já existe no workspace

- `wayland-protocols`: o Smithay pede `0.32.8`; o workspace
  já pina `=0.32.9` (satisfaz `>=0.32.8, <0.33`). As features
  `server` + `unstable` (pedidas pelo Smithay) unificam-se com
  `client` + `staging` (já usadas): o build do
  `wayland-protocols` passa a incluir os dois lados, mesma
  versão 0.32.9.
- `wayland-protocols-wlr`: Smithay pede `0.3.8`; o workspace
  tem 0.3.9 (satisfaz). Feature `server` unifica-se com
  `client`.
- `wayland-backend`: Smithay pede `0.3.10`; o workspace tem
  0.3.17 (satisfaz).
- `xkbcommon`: o Smithay pede `0.8.0`; o workspace usa
  `0.9.0` (não satisfaz `>=0.8, <0.9`). O Cargo resolve DUAS
  versões do `xkbcommon` (0.8.x para o Smithay, 0.9.x para o
  `polvo-system`/`polvo-shell`). Aceito nesta fase: as duas
  linkam o mesmo libxkbcommon 1.6.0 do sistema e não se
  misturam (tipos distintos, sem conversão entre elas).
  Reavaliar se o Smithay subir para 0.9 numa release futura.
- `glow 0.16`: o Smithay (`renderer_glow`, fora) pediria a
  mesma versão que o workspace já usa — sem conflito quando
  essa feature entrar.

## Dependências de sistema (build)

- Já instaladas no host ou no sysroot durável `./.sysroot`
  (Fases 2/5/6): libdrm, libinput, libseat, libudev,
  wayland-server, xkbcommon.
- Falta que a Fase 10 cobriu **sem instalar nada no sistema**:
  `libgbm-dev` 25.2.8-0ubuntu0.24.04.5 (o runtime `libgbm1`
  já existia, mas sem `gbm.h`, sem `libgbm.so` e sem
  `gbm.pc` o `gbm-sys` não linka e o `build.rs` do Smithay
  não sonda os modificadores). Baixado do arquivo Ubuntu
  (`archive.ubuntu.com`, HTTP 200) e extraído para
  `./.sysroot` (mesmo padrão das Fases 5/6: download +
  extração, nada instalado). Arquivos: `usr/include/gbm.h`,
  `usr/include/gbm_backend_abi.h`,
  `usr/lib/x86_64-linux-gnu/libgbm.so` (symlink),
  `usr/lib/x86_64-linux-gnu/pkgconfig/gbm.pc`.
- No alvo (Debian 13): `libgbm-dev` existe no trixie como
  pacote de build; no runtime da ISO basta `libgbm1`
  (já presente via Mesa). O empacotamento do compositor
  (fase futura) deve listar `libdrm2`, `libgbm1`,
  `libinput10`, `libseat1`, `libudev1` como runtime.

## Consequência

- O MSRV do workspace continua 1.75; o piso real de build do
  workspace passa a ser 1.80.1 por causa do Smithay — abaixo
  do 1.85.1 do Debian 13, portanto sem bloqueio. Se uma
  release futura do Smithay exigir > 1.85.1, a 0.7.0 fica
  pinada até o alvo subir de Rust.
- `Cargo.lock` ganha o Smithay e a sua árvore (calloop 0.14,
  drm 0.14, gbm 0.18, input 0.9, libseat 0.2.3, udev 0.9,
  wayland-server 0.31, wayland-protocols-misc 0.3, xkbcommon
  0.8.x em duplicata — ver acima).
