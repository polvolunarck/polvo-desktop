# 0005 — Cliente Wayland da Fase 2: wayland-client direto, sem SCTK

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 2 precisa conectar ao Wayland, enumerar saídas,
  criar superfícies layer-shell e ler entrada. As dev libs foram
  instaladas com autorização (libwayland 1.22.0, wayland-protocols
  1.45, libegl/libgles 1.7.0, libdrm 2.4.125, libinput 1.25.0,
  libseat 0.8.0, libpipewire 1.0.5, libnm 1.46.0).
- Decisão:
  - `wayland-client 0.31.15` (rust-version 1.71, MIT, mantido pelo
    time Smithay, ativo): API de conexão, fila de eventos e
    `Dispatch`.
  - `wayland-protocols 0.32.9` **fixado com `=`** (rust-version 1.65,
    MIT): declarado no workspace para travar a versão transitiva
    exigida pelo wlr. A versão mais recente da série, 0.32.13,
    exige Rust 1.86 — acima do Rust 1.85.1 do Debian 13 (alvo) — e
    por isso NÃO pode ser usada. O uso direto (xdg-shell) chega na
    Fase 4. Reavaliar o pin quando o alvo subir de toolchain.
  - `wayland-protocols-wlr 0.3.9` (rust-version 1.65, MIT):
    `zwlr_layer_shell_v1`, o protocolo que o Niri (wlroots) oferece
    para painel/dock/overlay. Resolvido como 0.3.9 pela restrição do
    `wayland-protocols 0.32.9`.
  - Todas com `default-features = false, features = ["client"]`:
    sem o lado servidor, sem peso morto.
  - **Sem `smithay-client-toolkit` na Fase 2.** O SCTK 0.19.2 é
    estável e está empacotado no Debian trixie, mas traz seu próprio
    loop (calloop), suas máquinas de estado de registry/seat/output
    e `xkbcommon`; o Polvo precisa do loop de eventos explícito
    (redesenho parcial, suspensão de animações, política de idle
    das Fases 3 e 8) e usa os mesmos tipos gerados que o SCTK usa
    por baixo. Usar `wayland-client` direto é mais leve, com menos
    dependências transitivas, e mantém o mesmo caminho para o
    compositor próprio da Fase 10 (que também fala Wayland direto).
    Reavaliar o SCTK na Fase 4, se xdg-shell/popup/decorations
    pedirem.
  - SCTK 0.20/0.21 existem, mas não estão no trixie e exigem
    toolchain mais novo; fora do escopo da Fase 2.
- Consequência: o MSRV do workspace (1.75) NÃO muda — todas as
  crates acima exigem no máximo Rust 1.71.
- Limite: nada disto prova superfície real neste host (sem GPU,
  sem sessão Wayland, sem Niri). Ver `docs/STATUS.md`.
