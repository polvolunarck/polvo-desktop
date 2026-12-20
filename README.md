# Polvo Desktop

Ambiente gráfico Linux independente, inspirado na experiência de uso do
GNOME, com arquitetura, código, renderizador, shell e compositor
próprios. Faz parte do [Polvo OS](https://github.com/polvolunarck/polvo-OS),
mas o código-fonte do ambiente e do compositor vive neste repositório.

> **Estado:** código do ambiente e do compositor correspondente à
> Fase 28, empacotado na ISO oficial do Polvo OS até a Fase 36. As
> fases 29–36 foram principalmente correções de sistema, instalação,
> GNOME, teclado e Wi-Fi na ISO; a Fase 37 (Chromium como único
> navegador) foi preparada localmente e ainda não foi publicada. O
> histórico detalhado, com o que foi provado e o que continua sem
> prova no hardware real, está em [`docs/STATUS.md`](docs/STATUS.md).

## O que existe aqui

O projeto tem duas gerações que coexistem:

- **Shell sobre Niri:** o Niri cuida de janelas, workspaces, entrada,
  saídas e XWayland; o Polvo fornece painel, dock, overview, grade de
  aplicativos, busca, configurações rápidas, notificações e serviços
  próprios.
- **Compositor próprio:** `polvo-compositor`, escrito em Rust com
  Smithay, com backend DRM/KMS/GBM/EGL, libinput, libseat, XWayland,
  seleção X11↔Wayland e sessão própria no seletor de login. Layout
  flutuante estilo GNOME: janela centralizada, mover/redimensionar
  Wayland e X11, snap nas bordas, maximizar/tela cheia/minimizar,
  atalhos configuráveis (seção `[shortcuts]` da config), decoração
  do servidor (xdg-decoration, com CSD respeitado), escala
  fracionária com viewporter, xdg-activation, seleção primária
  entre clientes Wayland, cursor-shape, workspaces dinâmicos
  estilo GNOME (um vazio sempre no fim, mover janela com
  Super+Shift+1..9), animações simples (abrir/fechar/
  minimizar, maximizar/snap e deslize de workspace,
  desligáveis com `animations = false`), tela de bloqueio
  real com relógio gigante `HH:MM:SS` em fundo preto
  (Super+L, inatividade configurável, desbloqueio pela
  senha via PAM; `ext-session-lock-v1` para clientes de
  trava externos), buffers `linux-dmabuf` e IPC próprio no
  mesmo formato do Niri —
  é por ele que o shell mostra painel, dock e overview (toque
  em Super) com as janelas reais nesta sessão. Ele é uma
  opção experimental e não substitui o GNOME como sessão padrão atual
  do Polvo OS nem remove a sessão sobre Niri.

Linguagem principal: **Rust**. Sem Electron, Chromium ou aplicativo web
como base da interface e sem GTK4 como renderizador. O backend gráfico
prioritário é OpenGL ES 2.0, pensado para hardware antigo como Intel
Ironlake, com renderização por software como alternativa.

Prioridades do projeto, nesta ordem: desempenho, estabilidade, baixo
consumo de recursos, compatibilidade, experiência visual e facilidade
de manutenção.

## Estrutura

```text
polvo-desktop/
├── Cargo.toml                 workspace Rust
├── crates/
│   ├── polvo-apps/            catálogo e lançamento de aplicativos
│   ├── polvo-compositor/      compositor Wayland próprio (Smithay)
│   ├── polvo-config/          configuração TOML
│   ├── polvo-core/            erros, logs e tipos comuns
│   ├── polvo-ipc/             IPC com o Niri e com o compositor próprio
│   ├── polvo-renderer/        cena e abstração de renderização
│   ├── polvo-renderer-gles/   backend OpenGL ES 2.0
│   ├── polvo-renderer-software/ backend por software
│   ├── polvo-session/         sessão e logind
│   ├── polvo-shell/           painel, dock, overview e grade
│   ├── polvo-system/          NetworkManager, BlueZ, PipeWire etc.
│   ├── polvo-text/            texto com cosmic-text
│   └── polvo-wayland/         cliente Wayland e layer-shell
├── apps/
│   ├── polvo-runner/          lançador de aplicativos
│   └── polvo-settings/        configurações
├── packaging/                 pacote Debian e sessões Wayland
├── docs/
│   ├── STATUS.md              histórico e estado por fases
│   ├── architecture/          arquitetura e auditoria inicial
│   ├── benchmarks/            medições registradas
│   ├── compatibility/         matriz de compatibilidade
│   └── decisions/             decisões de arquitetura (ADRs)
└── tests/                     notas dos testes de integração
```

A evidência bruta das fases — logs, capturas, discos de VM e ISOs —
não é publicada neste repositório por tamanho e por conter artefatos
locais. Os resultados e limites de cada prova estão resumidos em
`docs/STATUS.md` e nas ADRs.

## Compilar

Alvo principal: Debian 13 (Trixie), amd64, com Rust 1.85.1. O código
também é conferido com uma toolchain stable mais nova durante o
desenvolvimento.

Dependências de sistema para compilar no Debian/Ubuntu:

```sh
sudo apt install build-essential pkg-config \
  libwayland-dev libegl-dev libgles-dev libdrm-dev libinput-dev \
  libseat-dev wayland-protocols libxkbcommon-dev libpipewire-0.3-dev \
  libnm-dev
```

Depois:

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Para gerar os binários otimizados:

```sh
cargo build --release
```

Os principais binários são `polvo-shell`, `polvo-compositor`,
`polvo-settings` e `polvo-runner`.

> Se `packaging/debian/rules` ou os lançadores em
> `packaging/session/` perderem o bit executável ao baixar o código,
> restaure com:
>
> ```sh
> chmod +x packaging/debian/rules packaging/session/polvo-*-session
> ```

## Empacotamento e instalação

Os arquivos de empacotamento Debian e as entradas de sessão Wayland
ficam em `packaging/`. O pacote instala as sessões **Polvo Desktop**
(sobre Niri) e **Polvo Desktop (compositor próprio)** sem apagar nem
substituir outras sessões existentes. Detalhes em
[`docs/installation.md`](docs/installation.md) e
[`packaging/README.md`](packaging/README.md).

## Licença

MIT — ver [`LICENSE`](LICENSE). A decisão está registrada em
`docs/decisions/0001-license-mit.md`.
