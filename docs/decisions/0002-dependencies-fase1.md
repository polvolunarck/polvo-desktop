# 0002 — Dependências da Fase 1 e MSRV

- Data: 2026-12-08
- Estado: aceita
- Contexto: auditoria (Fase 0) mostrou Rust ausente no host; apt do
  Ubuntu 24.04 oferece 1.75.0 e do Debian 13 trixie, 1.85.1.
- Decisão:
  - Workspace em **edition 2021**, `rust-version = "1.75"`.
  - Fase 1 usa só: `thiserror 2.0` (erros), `log 0.4` + `env_logger
    0.11` (log), `serde 1.0` + `serde_json 1.0` (IPC/config),
    `toml 0.8` (config). Todas mantidas, licença MIT/Apache-2.0,
    sem dependências nativas pesadas, compatíveis com Rust 1.75.
  - **Nenhuma** dependência Wayland/GLES/D-Bus na Fase 1, mesmo que o
    projeto final as exija. Elas entram na fase que as usa (2, 3, 5),
    com MSRV reavaliado então.
- Motivo: edition 2024 exigiria Rust >= 1.85 e quebraria o build com
  o apt do Ubuntu 24.04; dependência sem uso é peso morto e risco de
  build (ex.: `wayland-client` exigiria `libwayland-dev` e protocolos
  que ainda não existem aqui).
- Dependências futuras já previstas (sem versão fixada — fixar na
  fase correspondente, após checar MSRV, manutenção e licença):
  `wayland-client`, `smithay-client-toolkit`, `wlr-layer-shell`
  (via protocolos vendidos), `glow` ou `glutin`/`egl` (GLES2),
  `cosmic-text` (texto), `zbus` (D-Bus). Se alguma exigir MSRV maior
  que 1.75, o `rust-version` sobe junto com registro aqui.
