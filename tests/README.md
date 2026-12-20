# Testes

- `renderer/`: testes e benchmarks do renderizador (Fase 3). Hoje só
  os testes unitários em `crates/polvo-renderer-software` e
  `crates/polvo-renderer`.
- `integration/`: testes de integração (shell + IPC + Wayland) — Fase 2+.
- `performance/`: cenários da metodologia em
  `docs/benchmarks/README.md` — Fase 8.

Regra: teste que não roda não conta. Nada aqui afirma resultado
nenhum até `cargo test` passar após a instalação do Rust.
