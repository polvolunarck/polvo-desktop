# Packaging — Polvo Desktop 0.1 (Fase 9)

Empacotamento Debian do Polvo Desktop. Decisões e verificação
nome a nome no índice do trixie: ver
`docs/decisions/0016-empacotamento-fase9.md`. Instalação e uso:
ver `docs/installation.md`.

## O que o pacote contém

`polvo-desktop_0.1.0-1_amd64.deb`:

| Arquivo no pacote | Origem |
|---|---|
| `/usr/bin/polvo-shell` | `target/release/polvo-shell` |
| `/usr/bin/polvo-settings` | `target/release/polvo-settings` |
| `/usr/bin/polvo-runner` | `target/release/polvo-runner` |
| `/usr/bin/polvo-desktop-session` | `packaging/session/polvo-desktop-session` |
| `/usr/share/polvo-desktop/niri-polvo.kdl` | `packaging/session/niri-polvo.kdl` |
| `/usr/share/polvo-desktop/config.toml.example` | `packaging/config-example/config.toml.example` |
| `/usr/share/wayland-sessions/polvo.desktop` | `packaging/session/polvo.desktop` |
| `/usr/share/doc/polvo-desktop/*` | `debian/changelog`, `debian/copyright`, este README |

Sem `postinst`/`prerm` (nada precisa deles — ver ADR 0016) e sem
unidade systemd instalada: o shell é lançado pela sessão via
`spawn-at-startup` do Niri, não por um serviço.

## Dependências (resumo)

- `Depends`: `libc6`, `libgcc-s1`, `libwayland-client0`,
  `libpipewire-0.3-0t64`, `libxkbcommon0`, `fonts-cantarell`
  (só o que o `ldd` + o uso real provam; o nome certo do
  PipeWire no trixie tem o sufixo `t64` — `libpipewire-0.3-0`
  NÃO existe).
- `Recommends`: `niri` (só no Dux Labs, fora do Debian — por
  isso não é `Depends`), `dbus`, `libegl1`, `libgles2`.
- `Suggests`: `foot`, `swaybg`, `mako-notifier`,
  `network-manager-gnome`, `gnome-keyring`.

## Reconstruir o .deb

Pré-requisitos: Rust (stable ou 1.85.1, o do Debian 13) e as
dev libs das Fases 2/5. Neste host, o build usa o sysroot local:

```sh
. ./build-env.sh
cargo build --release --locked
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

Montagem (o `debian/rules` documenta o build futuro com
debhelper, mas NÃO foi executado via `debuild` aqui — falta o
toolchain no host e a tarefa proíbe instalar; ver ADR 0016).
O script monta a árvore de staging a partir dos binários release
+ `packaging/` (mesma lista do `debian/install`), com `chmod 755`
explícito nos binários e no lançador — lição do Polvo OS
(build #75): nenhum transporte preserva `+x` por garantia, o
modo é restaurado NO BUILD:

```sh
sh packaging/build/build-deb.sh
# saída: packaging/build/polvo-desktop_0.1.0-1_amd64.deb
```

Verificação após montar:

```sh
dpkg-deb --info packaging/build/polvo-desktop_0.1.0-1_amd64.deb
dpkg-deb --contents packaging/build/polvo-desktop_0.1.0-1_amd64.deb
# modos 755: polvo-shell, polvo-settings, polvo-runner,
# polvo-desktop-session; resto 644.
```

Build futuro com debhelper (quando houver o toolchain):

```sh
dpkg-buildpackage -us -uc
```

## systemd (referência, NÃO instalada)

`packaging/systemd/polvo-shell.service` é só referência
documentada: a sessão é lançada pelo greeter/compositor, não
por um serviço solto. Não habilitar, não instalar no `.deb`
(ver ADR 0016, seção 5).

## Lição do Polvo OS (build #75)

A Contents API do GitHub não preserva o bit executável: o
`polvo-grid` chegou na ISO com modo 644 e não abriu. O
empacotamento do Polvo Desktop garante `+x` nos binários e no
lançador **no build** (`debian/rules`, `chmod` na montagem do
staging), nunca presumindo que o transporte preserva o modo.
O modo é verificado no `.deb` montado antes de declarar a fase
pronta.
