# Auditoria inicial — Fase 0

Data: 2026-12-08. Autor: coordenador do Polvo Desktop (subagente).
Método: comandos executados neste ambiente; nada foi instalado ou
modificado no sistema. Valores abaixo são saídas reais, não estimativas.

## 1. Ambiente disponível aqui (host de desenvolvimento)

| Item | Valor verificado |
|---|---|
| SO | Ubuntu 24.04.5 LTS (Noble Numbat), `PRETTY_NAME` de `/etc/os-release` |
| Kernel | Linux 7.0.0-44-generic x86_64 (`uname -a`) |
| CPU | AMD EPYC 9D25, 4 vCPU (`lscpu`); VM KVM |
| RAM | 7,8 GiB total; 6,8 GiB em uso no momento da medição (`free -h`) |
| Disco | 125 GiB livres em `<home do host de desenvolvimento>` (`df -h`) |
| GPU | **nenhuma**: `/dev/dri/` não existe; `lspci` sem VGA/display |
| Sessão gráfica | **nenhuma**: `WAYLAND_DISPLAY`, `XDG_SESSION_TYPE`, `DESKTOP_SESSION` vazios; sem `/run/user/*/wayland*`; sem `/usr/share/wayland-sessions` e sem `/usr/share/xsessions` |
| systemd | 255 (255.4-1ubuntu8.19) |
| D-Bus | daemon 1.14.10 |
| gcc / make / cmake / git / python3 | 13.3.0 / 4.3 / 3.28.3 / 2.43.0 / 3.12.3 |
| clang | ausente (`command not found`) |

Consequência: **neste ambiente não é possível testar Wayland, Niri,
EGL ou qualquer saída gráfica**. Testes gráficos reais só no Polvo OS
(ISO) ou numa máquina com GPU/sessão Wayland.

## 2. Rust — AUSENTE (bloqueador da Fase 1)

| Checagem | Resultado |
|---|---|
| `rustc`, `cargo`, `rustup` | `command not found` (os três) |
| `~/.cargo`, `~/.rustup`, `/usr/local/cargo` | não existem |
| `find / -maxdepth 4 -name cargo` | nada |
| apt (Ubuntu 24.04) | `rustc`/`cargo` 1.75.0+dfsg0ubuntu1, candidato disponível, **não instalado** |
| Debian 13 trixie (alvo) | `rustc`/`cargo` 1.85.1+dfsg1-1+deb13u1 (packages.debian.org, conferido por busca em 2026-12-08) |
| rustup stable | ~1.99.x em nov/2026 (fonte secundária); `static.rust-lang.org` responde HTTP 200 — o instalador é alcançável |
| crates.io | HEAD via proxy retornou 403 — **inconclusivo**; retestar no primeiro `cargo fetch`, não presumir bloqueio nem acesso |

Decisão derivada: workspace em **edition 2021, `rust-version = "1.75"`**
(ver `docs/decisions/0002-dependencies-fase1.md`). Edition 2024 exige
Rust >= 1.85 e quebraria o build com o apt do Ubuntu 24.04.

## 3. Wayland / EGL / gráficos — parcial

Presentes (runtime e/ou -dev):

- `libwayland-client0` 1.22.0-2.1build1, `libwayland-dev` 1.22.0 (dev presente)
- `libwayland-egl1` 1.22.0, `libwayland-cursor0`, `libwayland-server0`
- `libxkbcommon-dev` 1.6.0-1build1
- `libdrm2` 2.4.125 (runtime), `libgbm1`, Mesa 25.2.8 (runtime DRI)
- `libudev-dev` 255.4, `pkg-config` 1.8.1
- `libpipewire-0.3-0t64` 1.0.5 (runtime), `libpulse0` 16.1 (runtime)

Ausentes (todos com candidato apt, nenhum instalado):

- `libegl-dev` (1.7.0-1build1), `libgles-dev` (1.7.0-1build1) — **sem eles não há build GLES2**
- `libdrm-dev` (2.4.125), `libinput-dev` (1.25.0), `libseat-dev` (0.8.0)
- `wayland-protocols` (1.45) — **sem ele não há layer-shell/xdg-shell para vender**
- `libpipewire-0.3-dev` (1.0.5), `libnm-dev` (1.46.0)
- `glxinfo`, `eglinfo`, `wayland-info`, `weston-info` — ausentes

## 4. Niri — AUSENTE aqui (esperado)

- `niri`: `command not found`; sem `~/.config/niri/`; sem sessão.
- No alvo (Polvo OS 0.1) o Niri vem do repositório Dux Labs
  (`http://download.opensuse.org/repositories/home:/duxlabs-dev:/dux-repo/Debian_13/`,
  ver `<workspace>/polvo-os/config/archives/dux-labs.list.chroot`).
  Não existe pacote `niri` no Debian Trixie nem no Ubuntu 24.04.
- IPC do Niri: socket via variável `NIRI_SOCKET` (a confirmar contra a
  documentação do Niri na Fase 2; nada de protocolo foi implementado na
  Fase 1 além de resolver o caminho e validar JSON).

## 5. Contexto: Polvo OS 0.1 (lido, não modificado)

- `<workspace>/polvo-os/`: Debian 13 Trixie amd64, live-build, kernel
  6.12.117, Niri + Waybar (2 instâncias: barra + dock) + Fuzzel +
  swaybg + foot + swaylock + mako-notifier + nm-applet.
- `config.kdl`: layout com `struts { top 32, bottom 48 }` (espaço
  reservado para painel e dock), atalhos Mod+T/D/E/R/A/O/Q/L,
  `spawn-at-startup` para waybar, swaybg, mako, nm-applet, gnome-keyring.
- Grade de apps atual: `polvo-grid` (Python 3 + PyGObject + GTK 3 +
  gtk-layer-shell, `/usr/local/bin/polvo-grid`, Mod+A). Build #75
  (2026-12-08): a grade chegou na ISO com modo 644 (a Contents API do
  GitHub não preserva +x) e não abre — correção escolhida: `chmod +x`
  no workflow antes do build. **Lição para este projeto: empacotamento
  deve garantir o bit executável no build, nunca presumir que o
  transporte o preserva** (ver `packaging/`).
- Hardware alvo: i3 de 1ª geração, vídeo integrado Intel (Ironlake),
  OpenGL 2.1. O backend GLES2 deve se limitar a OpenGL ES 2.0 — nada
  de recursos GL3. Sem aceleração garantida: backend por software é
  fallback obrigatório, não opcional.

## 6. O que falta instalar (NÃO instalado — sem autorização)

Nada abaixo foi instalado. Comandos para quando o usuário autorizar:

```sh
# 1) Rust — recomendado: rustup stable (por usuário, sem tocar no sistema)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
#    alternativa apt (Ubuntu 24.04): sudo apt install rustc cargo  # 1.75.0
#    alternativa apt (Debian 13):   sudo apt install rustc cargo  # 1.85.1

# 2) Dev libs para as fases 2-3 (host Ubuntu 24.04 / Debian 13):
sudo apt install libwayland-dev libegl-dev libgles-dev libdrm-dev \
    libinput-dev libseat-dev wayland-protocols libxkbcommon-dev \
    pkg-config libpipewire-0.3-dev libnm-dev
```

Ordem: (1) é o único bloqueador da Fase 1. As dev libs do item (2)
só bloqueiam as fases 2 (Wayland) e 3 (GLES2); a Fase 1 foi escrita
para compilar sem elas (só dependências puras + std).

## 7. Limitações reais registradas

1. Sem Rust aqui: `cargo build` / `cargo test` **não foram executados**;
   a Fase 1 está como "estrutura + código escritos, compilação NÃO
   verificada" (ver `docs/STATUS.md`).
2. Sem GPU/sessão Wayland aqui: nada de teste visual neste host.
3. Host (Ubuntu 24.04, kernel 7.0) ≠ alvo (Debian 13, kernel 6.12):
   versões de Rust e libs divergem; o build de referência é no alvo
   ou em container Debian 13.
4. `crates.io` com acesso inconclusivo (403 no HEAD via proxy).
5. Niri ausente: IPC só será testado na ISO/sessão real.

## 8. Adendo — Rust instalado (2026-12-08 17:43 -03)

Autorização do usuário: "Pode instalar o Rust via rustup".
Instalado por usuário, sem pacote apt: rustup 1.29.3, rustc 1.100.1,
cargo 1.100.1, toolchain `stable-x86_64-unknown-linux-gnu`
(components rustfmt + clippy instalados). crates.io acessível: o
primeiro `cargo build` baixou thiserror/serde/toml/etc. sem erro —
o 403 no HEAD via proxy (§2) era inconclusivo e não se confirmou.
Fase 1 concluída com esse toolchain; ver `docs/STATUS.md`.

## 9. Adendo — dev libs instaladas + Fase 2 (2026-12-08 17:49 -03)

Autorização do usuário: "Pode instalar as dev libs". Instaladas via
apt (`sudo apt install`, sem erro): libwayland-dev 1.22.0-2.1build1,
libegl-dev 1.7.0-1build1, libgles-dev 1.7.0-1build1, libdrm-dev
2.4.125-1ubuntu0.1~24.04.2, libinput-dev 1.25.0-1ubuntu3.7,
libseat-dev 0.8.0-1, wayland-protocols 1.45-1~ubuntu0.24.04.2,
libxkbcommon-dev 1.6.0-1build1, pkg-config 1.8.1-2build1,
libpipewire-0.3-dev 1.0.5-1ubuntu3.3, libnm-dev 1.46.0-1ubuntu2.9.
Nada além dessa lista foi instalado.

Dependências Rust da Fase 2 (ver `docs/decisions/0005-*.md`):
wayland-client 0.31.15, wayland-protocols 0.32.9 (fixado com `=`,
pois 0.32.13 exige Rust 1.86 > 1.85.1 do Debian 13),
wayland-protocols-wlr 0.3.9, wayland-backend 0.3.17. Sem SCTK.

Limite que permanece: `/dev/dri` continua inexistente,
`WAYLAND_DISPLAY` vazio, sem sessão Wayland e sem Niri neste host
— a superfície real da Fase 2 NÃO foi testada aqui (ver
`docs/STATUS.md`).
