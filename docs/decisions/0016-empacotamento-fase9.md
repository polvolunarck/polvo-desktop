# 0016 — Empacotamento (Fase 9): .deb, sessão Wayland e dependências

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 9 empacota o Polvo Desktop 0.1 como `.deb`
  (`polvo-desktop_0.1.0-1_amd64.deb`) com sessão Wayland própria,
  para instalar no Polvo OS 0.1 (Debian 13 + Niri via Dux Labs) e,
  quando possível, num Debian 13 puro. O rascunho anterior
  (`packaging/debian/control`) estava errado em quase tudo: pedia
  `niri` como `Depends`, `libpipewire-0.3-0` (nome que não existe
  no trixie), `libegl1`/`libgles2`/`dbus` como `Depends`, e não
  listava fonte nenhuma — e o shell sem fonte não renderiza texto.

## Decisões

### 1. `niri` é `Recommends`, nunca `Depends`

- O Niri NÃO está no Debian 13 (nem no backports): a página
  `packages.debian.org/trixie/niri` devolve erro ("package not
  available in this suite", conferido em 2026-12-08). Ele só existe
  no repositório Dux Labs (OBS `home:duxlabs-dev:dux-repo`,
  `Debian_13`), o mesmo que o Polvo OS já usa
  (`config/archives/dux-labs.list.chroot`).
- Como `Depends`, o pacote seria **não-instalável** num Debian
  puro (o apt recusaria por dependência insatisfazível). Como
  `Recommends`, instala em qualquer lugar: no Polvo OS o Niri já
  está na imagem (o `Recommends` é satisfeito); num Debian puro
  sem o repo Dux Labs, o apt instala o pacote e avisa que o Niri
  falta — e os binários (`polvo-settings`, `polvo-runner`) e o
  `polvo-shell` (que falha limpo sem Wayland) continuam usáveis.
- O mesmo raciocínio vale para qualquer dependência fora do
  trixie: fora do índice do Debian 13, no máximo `Recommends` ou
  `Suggests`, nunca `Depends`.
- Fonte: índice do Debian 13 conferido em 2026-12-08 (esta ADR,
  seção "Verificação") + lista do Polvo OS
  (`config/package-lists/polvo.list.chroot`, que documenta o Niri
  como Dux Labs desde 2026-12-07).

### 2. Dependências runtime: só o que o `ldd` e o uso real provam

`ldd` nos binários release (2026-12-08, host Ubuntu 24.04 — os
nomes `.so` são os mesmos no trixie; cada pacote foi conferido
no índice do trixie, seção "Verificação"):

| `.so` (ldd) | Binários | Pacote no trixie |
|---|---|---|
| `libwayland-client.so.0` | polvo-shell | `libwayland-client0` |
| `libpipewire-0.3.so.0` | polvo-shell, polvo-settings | `libpipewire-0.3-0t64` |
| `libxkbcommon.so.0` | polvo-shell | `libxkbcommon0` |
| `libc.so.6`, `libm.so.6` | os três | `libc6` |
| `libgcc_s.so.1` | os três | `libgcc-s1` |
| `libffi.so.8` | polvo-shell (via libwayland) | — (transitivo: dep de `libwayland-client0`) |

- `libpipewire-0.3-0` **não existe** no trixie — é o erro que o
  rascunho tinha. O nome certo é `libpipewire-0.3-0t64` (renomeado
  na transição `time_t` de 64 bits; a página do pacote no trixie
  mostra versão 1.4.2-1). A lição do skill vale aqui: o nome
  "óbvio" era o errado.
- `libegl1`/`libgles2` NÃO são `Depends`: nada linka EGL/GLES —
  o `khronos-egl` carrega a `libEGL` por `dlopen` em runtime (ADR
  0007) e, sem ela, o backend GLES falha limpo e o software
  assume. São `Recommends` (o caminho principal, GLES, precisa
  delas para existir).
- `libdrm2` NÃO é dependência: nada linka libdrm (DRM é coisa do
  compositor, não do cliente). `libdbus-1-3` NÃO é dependência:
  o D-Bus é `zbus` puro Rust (ADR 0009) — o binário fala com o
  socket do barramento, não linka `libdbus`. O pacote `dbus`
  (o daemon do barramento da sessão) é `Recommends`: sem ele os
  recursos D-Bus ficam "indisponível" e o shell continua rodando.
- `xkb-data` e `libffi8` não são listados: são dependências de
  `libxkbcommon0` e `libwayland-client0` e vêm junto.

### 3. Fonte: `fonts-cantarell` é `Depends`

- O motor de texto (`polvo-text`, cosmic-text/fontdb) usa
  `Family::SansSerif` e falha limpo sem nenhuma fonte no sistema
  (Fase 3: "Falha limpa sem fonte no sistema"). Sem fonte, o shell
  não desenha painel, dock nem grade — é requisito duro, não
  enfeite. Por isso `Depends`, não `Recommends`.
- Escolha: `fonts-cantarell` (0.303.1-4 no trixie, família
  sans-serif) porque é a ÚNICA fonte que o Polvo OS já traz
  (`polvo.list.chroot`, seção "Aparência") — no alvo, o `Depends`
  já está satisfeito e não pesa nada novo. Num Debian puro, o apt
  puxa 111 kB. O `fontdb` escaneia `/usr/share/fonts` direto
  (sem fontconfig), então qualquer fonte sans instalada resolve;
  a Cantarell é a garantia mínima empacotada.
- Não inventado: o nome foi conferido no índice do trixie
  (seção "Verificação") e a presença no Polvo OS, na lista.

### 4. Sessão Wayland: lançador + config do Polvo + `.desktop`

- `/usr/bin/polvo-desktop-session` (script shell, `+x`): executa
  `niri --session --config /usr/share/polvo-desktop/niri-polvo.kdl`
  e nada mais. `exec` para o processo da sessão ser o Niri.
- `--config` CONFIRMADO na documentação oficial do Niri (wiki,
  "Configuration: Introduction", espelho lido em 2026-12-08 em
  `https://highorderlogic.github.io/niri-docs/configuration/introduction.html`):
  "To use a different config file path, pass it in the `--config`
  or `-c` argument to `niri`." E: "`--config` always takes
  precedence" sobre `$NIRI_CONFIG`; se o caminho não apontar
  para um arquivo real, a config não é carregada (por isso o
  lançador verifica o arquivo antes e sai 1 com mensagem clara).
- `--session` é o modo documentado para lançamento por
  gerenciador de login ("Start as a session: set up the
  environment and integrate with systemd and D-Bus"). Se causar
  problema num sistema sem systemd, basta removê-lo — o
  `--config` sozinho continua valendo (registrado no cabeçalho
  do lançador).
- `/usr/share/polvo-desktop/niri-polvo.kdl` é um SNAPSHOT do
  config do Polvo OS (`config/includes.chroot/etc/skel/.config/
  niri/config.kdl`, copiado em 2026-12-08): mesmos input/output/
  layout/atalhos; a única troca funcional é o autostart — sobe
  `polvo-shell` em vez das duas instâncias da Waybar (sem
  `layer-rule` da waybar). O cabeçalho do arquivo diz a origem,
  a data e que precisa ser RE-SINCRONIZADO quando o config do
  Polvo OS mudar. O papel de parede continua sendo o do Polvo OS
  (`/usr/share/backgrounds/polvo-os-wallpaper.jpg`, que NÃO faz
  parte deste pacote; num Debian puro sem o arquivo, o swaybg
  falha e não há papel de parede — a sessão continua).
- Mod+A continua abrindo o `polvo-grid` do Polvo OS e Mod+O o
  `toggle-overview` do Niri: o `polvo-shell` não tem gatilho por
  linha de comando para a sua própria grade/overview (o `main.rs`
  não aceita argumentos; a grade abre pelo botão lançador do dock
  e a overview pelo "Atividades" do painel). Trocar os atalhos
  para o shell é trabalho futuro (gatilho CLI/IPC), não desta
  fase — e está anotado no cabeçalho do `.kdl`.
- `/usr/share/wayland-sessions/polvo.desktop` (`Name=Polvo
  Desktop`, `Exec`/`TryExec=/usr/bin/polvo-desktop-session`,
  `DesktopNames=Polvo`, `Comment` em pt-BR). Sem linha `Icon`:
  não há ícone do Polvo Desktop nesta fase (`assets/` está
  vazio) e referenciar um ícone inexistente seria pior que não
  ter — o ícone fica para a identidade visual. Validado
  manualmente (não há `desktop-file-validate` neste host; ver
  "Verificação"): chaves obrigatórias presentes, grupo
  `[Desktop Entry]`, `Type=Application`, sem erro de parse.
- A sessão NÃO substitui nenhum desktop existente: o usuário
  escolhe "Polvo Desktop" no login e volta ao Niri (ou outro)
  escolhendo a outra sessão. Nada do Polvo OS é removido ou
  alterado por este pacote.

### 5. systemd: a unidade NÃO é instalada nem habilitada

- `packaging/systemd/polvo-shell.service` continua sendo só
  referência documentada em `packaging/`. O shell é um cliente
  layer-shell lançado pela sessão via `spawn-at-startup` do Niri,
  não um daemon: ele morre com a sessão e renasce com ela; um
  serviço `systemd --user` solto poderia subir o shell fora de
  uma sessão (sem Wayland) ou duplicá-lo. Por isso o `.deb` não
  instala a unidade, não tem `postinst` que a habilite e o
  `control` não menciona systemd. Se um dia houver um motivo
  real para um serviço (ex.: servidor de notificações fora da
  sessão), será outra ADR.

### 6. Sem `postinst`/`prerm`: instalação limpa sem scripts

- Não há `postinst` nem `prerm` porque nada precisa deles: não
  há usuário/grupo a criar, daemon a habilitar, cache a gerar,
  nem arquivo de outro pacote a desviar. Os binários, a sessão,
  a config do Niri e o exemplo de config são arquivos comuns;
  `dpkg -r` os remove e não deixa nada para trás. A config do
  usuário (`~/.config/polvo/config.toml`) nunca é tocada pelo
  pacote — nem na instalação, nem na remoção (o exemplo fica em
  `/usr/share/polvo-desktop/config.toml.example` e nunca é
  copiado para a casa do usuário). Instalação/desinstalação limpa
  sem scripts é preferível a scripts que podem falhar no meio.

### 7. Ferramenta de build do `.deb`: `dpkg-deb --build` (staging)

- O `.deb` 0.1.0-1 foi montado com `dpkg-deb --build` a partir
  de uma árvore de staging montada dos binários release + os
  arquivos de `packaging/` (mesma lista do `debian/install`),
  com `chmod 755` explícito nos binários e no lançador no
  momento da montagem. Motivo: NÃO instalar `cargo-deb`,
  `debuild` nem o toolchain debhelper neste host (a tarefa
  proíbe instalar) — e o `dpkg-deb` já existe aqui (1.22.6).
- O `debian/rules` fica pronto e documentado para o build futuro
  com debhelper (`dpkg-buildpackage -us -uc`), incluindo o
  `chmod +x` explícito (lição do Polvo OS, build #75: a Contents
  API não preserva `+x` — o `polvo-grid` chegou com 644; o modo
  tem que ser restaurado NO BUILD, nunca presumido). Registrado
  honestamente: **o `rules` NÃO foi executado via `debuild`
  aqui** — a montagem por `dpkg-deb` produz o mesmo conteúdo
  (verificado por `dpkg-deb --contents` + modos, ver
  "Verificação"), mas o caminho debhelper só será provado quando
  houver um ambiente com o toolchain.
- `debian/control` tem `Build-Depends` com as dev libs do
  sistema (as mesmas da Fase 2/5) para esse build futuro. O
  `Maintainer` e o `changelog` não trazem endereço de contato:
  não há e-mail público conhecido do projeto — preencher um
  endereço real antes de qualquer upload para um repositório;
  nenhum endereço foi inventado aqui.

## Verificação (2026-12-08)

- Nomes no índice do Debian 13 (`packages.debian.org/trixie`,
  página de cada pacote lida):
  - Existem: `libc6` (2.41-12+deb13u5), `libgcc-s1` (14.2.0-19),
    `libwayland-client0`, `libxkbcommon0`,
    `libpipewire-0.3-0t64` (1.4.2-1), `libegl1` (1.7.0-1+b2),
    `libgles2` (1.7.0-1+b2), `fonts-cantarell` (0.303.1-4),
    `dbus` (1.16.2-2), `foot` (1.21.0-2), `swaybg` (1.2.1-1),
    `mako-notifier` (1.10.0-1), `network-manager-gnome`
    (1.36.0-3+b1), `gnome-keyring`.
  - NÃO existem no trixie: `niri` (página devolve erro) e
    `libpipewire-0.3-0` (página devolve "Package not available
    in this suite") — os dois nomes que o rascunho usava.
- `ldd` nos binários release: ver tabela na seção 2 (nenhum
  `.so` além dos listados; sem libEGL/libGLES/libdrm/libdbus).
- `.deb` verificado: `dpkg-deb --info`, `dpkg-deb --contents`
  (todos os arquivos listados), modos 755 nos três binários e
  no lançador, dependências declaradas, tamanho — ver
  `docs/STATUS.md` (Fase 9) e `docs/installation.md`.
- Teste isolado: `.deb` extraído com `dpkg-deb -x`; lançador
  testado contra um `niri` falso no PATH (registra os argumentos
  — confere `niri --session --config
  /usr/share/polvo-desktop/niri-polvo.kdl`, exit 0, e exit 1 com
  mensagem clara sem o arquivo de config); binários extraídos
  rodados sem sessão (`polvo-shell` recusa com exit 1,
  `polvo-settings status` honesto, `polvo-runner --list` lista os
  apps do host, exemplo de config validado por `polvo-settings
  show` com `XDG_CONFIG_HOME` temporário); `dpkg --root=<isolado>
  --dry-run -i` com exit 0 (não prova resolução de dependências
  — ver o item seguinte).
- Instalação real isolada: **feita e aprovada** — `debootstrap
  --variant=minbase trixie` (base instalada com sucesso) +
  `dpkg -i` do `.deb` com o fecho de dependências do trixie
  (38 pacotes, 14 MB, baixados do `deb.debian.org`): `polvo-desktop
  0.1.0-1` instalado (`ii`), `ldd` com todas as libs resolvidas
  no trixie, binários rodando (`polvo-shell` exit 1 sem Wayland,
  `polvo-settings` honesto, `polvo-runner --list` vazio no
  minbase), lançador contra `niri` falso com os caminhos reais
  instalados, `dpkg -r` limpo (todos os arquivos removidos) e
  reinstalação com exit 0. Ressalva: o `apt-get install` DIRETO
  dentro do chroot falhou por transporte (o apt do chroot não
  consegue falar com o proxy de egresso do sandbox — "Connection
  failed" no proxy — embora o TCP até o proxy funcione no chroot
  e o `curl` funcione no host); por isso as dependências foram
  baixadas no host e instaladas com `dpkg -i` no chroot. A
  resolução das dependências foi provada pelo próprio apt do
  chroot (`--print-uris` listou o fecho exato); só o download
  dentro do chroot não funcionou, por limite do sandbox, não do
  pacote. Detalhes em `docs/STATUS.md` (Fase 9).
- `desktop-file-validate` NÃO existe neste host: o
  `polvo.desktop` foi validado manualmente (chaves obrigatórias,
  grupo, `Type`, `Exec`/`TryExec` apontando para o lançador).
- Exemplo de config validado: copiado para um `XDG_CONFIG_HOME`
  temporário e lido por `polvo-settings show` (exit 0).

## Consequências

- O pacote instala num Debian 13 puro (só com o trixie) — a
  sessão só inicia com o repo Dux Labs + Niri, o que o
  `Recommends` deixa explícito sem travar a instalação.
- No Polvo OS, nada muda na imagem além dos arquivos do pacote:
  Niri, dbus, fontes, foot, swaybg, mako, nm-applet e keyring já
  estão lá; o `Depends`/`Recommends`/`Suggests` já estão
  satisfeitos, exceto o próprio pacote.
- O mako continua por enquanto (decisão de empacotamento do
  Polvo OS, ADR 0011): a central própria só assume o nome se o
  mako não estiver rodando. Remover o mako é uma linha no
  `.kdl` + uma linha na lista do Polvo OS — quando o usuário
  decidir.
- O `niri-polvo.kdl` precisa de re-sincronização manual com o
  config do Polvo OS; a divergência é silenciosa e está anotada
  no cabeçalho do arquivo.
