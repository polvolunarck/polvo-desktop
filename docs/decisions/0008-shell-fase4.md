# 0008 — Shell inicial da Fase 4: estado em Rust puro, apresentação por shm, IPC real do Niri

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 4 implementa painel, dock, overview, grade de
  apps e busca global sobre a trait `Renderer` (Fase 3), o cliente
  Wayland (Fase 2) e o motor de texto (Fase 3). Neste host não há
  GPU, sessão Wayland ou Niri, então toda a lógica é testável sem
  sessão e a apresentação real só será provada no alvo.

## Decisões

### 1. Correção do protocolo IPC do Niri (erro da Fase 1)

A Fase 1 implementou `parse_event` esperando
`{"Event": "WindowOpenedOrChanged", ...}`. Isso está **errado**:
o protocolo real do Niri (crate `niri-ipc`, conferido contra a
fonte 25.2.0 em docs.rs em 2026-12-08) usa enums serde com
tagging externo — o evento é um objeto com uma única chave, o
nome da variante:

```json
{"WindowOpenedOrChanged": {"window": {"id": 5, "title": "...", "app_id": "...", "pid": 123, "workspace_id": 1, "is_focused": true, "is_floating": false}}}
{"WorkspacesChanged": {"workspaces": [{"id": 1, "idx": 1, "name": null, "output": "HDMI-A-1", "is_active": true, "is_focused": true, "active_window_id": 5}]}}
{"WindowFocusChanged": {"id": 5}}
{"WindowClosed": {"id": 5}}
```

Requisições são uma linha JSON por conexão (`"EventStream"`,
`"Windows"`, `"Workspaces"`, `"Outputs"`, `"FocusedWindow"`,
`{"Action": {...}}`); a resposta é uma linha
`{"Ok": ...}` / `{"Err": "..."}`. O stream de eventos dá o
estado completo logo ao conectar (`WorkspacesChanged` /
`WindowsChanged` primeiro), então não é preciso pedir o estado
inicial separadamente. Ações usam conexões one-shot novas (o
mesmo padrão do `niri msg action ...`): a conexão do event
stream é só de leitura depois do `EventStream`.

O `polvo-ipc` foi reescrito para esse formato, com tipos
`Window` / `Workspace` / `KeyboardLayouts` fiéis aos campos do
`niri-ipc` 25.2.0 e parse tolerante (campos desconhecidos são
ignorados, eventos desconhecidos viram `Unknown` com o JSON
cru). Ressalva: o Niri do Polvo OS é 26.04+1.2; o `niri-ipc`
não é API-estável entre versões menores (o próprio crate
avisa), então campos novos podem aparecer — o parse tolerante
é a defesa, e a versão exata deve ser reconferida na prova no
alvo.

### 2. Arquitetura do shell: lógica pura + borda Wayland fina

O shell é dividido em duas partes:

- **Lógica pura** (`panel`, `dock`, `overview`, `grid`,
  `search`, `clock`, `keys`, `theme` em `polvo-shell`):
  modelos de estado + construção de `Scene` + hit-testing +
  navegação por teclado. Não conhece Wayland, EGL ou D-Bus.
  Tudo tem teste sem sessão.
- **Borda de apresentação** (`Shell::run`): conecta no
  Wayland, cria uma `Client` por superfície (painel, dock,
  overlay sob demanda), escolhe o backend (`GlesRenderer` via
  ponteiros brutos quando possível, `SoftwareRenderer` +
  `present_shm` como fallback) e roda o loop de eventos.

Um `Client` do `polvo-wayland` só segura uma layer-surface
(Fase 2); em vez de reescrever o cliente, o shell abre uma
conexão Wayland por superfície. Custo aceitável (3 conexões no
máximo, só painel/dock ficam abertas sempre) e sem acoplamento
novo.

### 3. Apresentação por shm (software) e ponteiros brutos (GLES)

- `polvo-wayland` ganhou `present_shm(width, height, pixels)`:
  cria um arquivo temporário com os pixels ARGB, um
  `wl_shm_pool`, um `wl_buffer` (formato `Argb8888`, ordem
  nativa little-endian — mesma do framebuffer de software),
  anexa, danifica e confirma. Buffers são destruídos quando o
  compositor emite `release` (`Dispatch<wl_buffer>`); no
  máximo 3 buffers vivos por superfície (o mais antigo é
  destruído se o compositor não liberar — documentado como
  risco de 1 quadro rasgado sob compositor travado, em troca
  de memória limitada).
- `polvo-wayland` ganhou `raw_display_ptr()` /
  `raw_surface_ptr()` (feature `system` do `wayland-client`,
  que liga `wayland-backend/client_system` e expõe
  `Backend::display_ptr` / `ObjectId::as_ptr`), para alimentar
  `GlesRenderer::new_from_wayland`. Sem essa feature os
  métodos não existiriam — a feature foi ligada no
  `polvo-wayland`, não no workspace.
- Ordem de tentativa no `run()`: GLES primeiro; se falhar
  (sem EGL/GPU), software + shm. O software é o fallback
  obrigatório do projeto (alvo Ironlake), não um modo de
  teste.

### 4. Relógio sem dependência nova: TZif em std puro

O painel precisa de hora/data locais. Em vez de adicionar
`chrono`/`time`, o `clock` lê `/etc/localtime` (ou `$TZ` como
caminho) e interpreta o formato TZif v2 em std puro, com
conversão civil (dias desde a época → ano/mês/dia/dia da
semana) por matemática inteira. Sem arquivo de fuso, cai para
UTC e registra o motivo. Rótulos em pt-BR ("ter, 08 dez").

### 5. Teclado: keycodes evdev, sem xkbcommon nesta fase

Os eventos de teclado do `polvo-wayland` chegam como keycode
evdev. A tradução para caractere é feita por tabela própria
(`keys.rs`) com os keycodes verificados em
`/usr/include/linux/input-event-codes.h` (letras, dígitos e
pontuação do layout US; modificadores Shift/Ctrl/Alt/Super
rastreados). Teclas de layout ABNT2 fora da tabela (ex.: `ç`)
e teclas mortas/compose ficam `Unknown` — a tradução completa
por xkbcommon (layout real, dead keys) é trabalho da Fase 5,
quando o D-Bus e os serviços chegam. Nada aqui finge que o
layout está certo.

### 6. Grade de apps: `.desktop` real, sem catálogo fictício

Novo crate `polvo-apps`:

- Parse real de arquivos `.desktop` (só o grupo
  `[Desktop Entry]`; chaves localizadas `pt_BR`/`pt` antes da
  base; `Exec` com códigos de campo `%f`/`%u`/etc. removidos e
  aspas respeitadas; `NoDisplay`/`Hidden`/`OnlyShowIn`/
  `NotShowIn`/`TryExec` respeitados; `Type` precisa ser
  `Application`).
- Varredura em `/usr/share/applications`,
  `~/.local/share/applications` e diretórios de export do
  Flatpak (`/var/lib/flatpak/exports/share/applications`,
  `~/.local/share/flatpak/exports/share/applications`), mais
  `XDG_DATA_DIRS`/`XDG_DATA_HOME`. Re-varredura quando o
  mtime de um diretório muda (sem inotify — sem dependência
  nova).
- Ícones: `IconResolver` procura o nome no tema hicolor e em
  `/usr/share/pixmaps` (png/svg/xpm); caminho absoluto é usado
  direto. Ícone ausente → o shell desenha um azulejo com a
  inicial do app (fallback explícito). Rasterização de PNG via
  crate `png` 0.17 (puro Rust, MSRV 1.70, cabe no 1.75/1.85);
  SVG não é decodificado nesta fase (fallback de inicial).
- Busca: índice em memória com haystacks normalizados
  (minúsculas + dobra de acentos pt-BR) sobre nome, nome
  genérico, palavras-chave, categorias e basename do `Exec`;
  pontuação determinística (nome exato > prefixo > contém >
  palavra). Varredura O(n) sobre strings pré-computadas — sem
  thread, sem bloqueio: centenas de apps, microssegundos.
- Lançamento: `Command` com argv do `Exec`, stdio nulo, sem
  esperar o filho. Terminal=true → o comando roda dentro do
  terminal padrão (o `Exec` já é o comando do app; o shell
  não inventa terminal).

### 7. Indicadores do painel: sysfs real, sem fingir serviço

Em `polvo-system` (a integração D-Bus completa é a Fase 5):

- Bateria: `/sys/class/power_supply/BAT*/capacity` + `status`
  (carregando/descarregando). Sem bateria → `Unavailable`.
- Rede: `/sys/class/net/*/operstate` (exceto `lo`); conectado
  se alguma interface estiver `up`. Sem interface up →
  desconectado (não "sem rede" inventado).
- Áudio: presença do socket do PipeWire/Pulse em
  `$XDG_RUNTIME_DIR` (servidor presente/ausente). Volume e
  mudo são Fase 5 (PipeWire).
- Leitores parametrizados pelo diretório-base para teste com
  sysfs falso.

### 8. Favoritos persistidos no TOML do usuário

`polvo-config` ganhou `favorites: Vec<String>` (ids de
`.desktop`), `config_path()` (`$XDG_CONFIG_HOME/polvo/
config.toml` ou `~/.config/polvo/config.toml`), `load_or_default()`
e `save()`. O dock lê/escreve essa lista; id desconhecido no
catálogo é ignorado (não some com erro).

### 9. O que é explicitamente NÃO-implementado (sem botão falso)

- Controle de Wi-Fi/Bluetooth/volume: o botão de
  configurações rápidas abre um overlay honesto listando os
  itens como "Fase 5/6" — não há toggle que não faça nada.
- Central de notificações: não existe nesta fase.
- Miniaturas de janelas no overview: o Niri não fornece
  miniaturas via IPC; os cartões mostram título/app/ícone.
- Fechar/organizar janelas: fechar (`CloseWindow`) e mover
  para workspace (`MoveWindowToWorkspace`) existem via IPC e
  são reais; redimensionar/arrastar não existem nesta fase.
- Busca global: apps (real) + ações do sistema com estado
  (`available: bool` + nota da fase); ação pendente aparece
  marcada e não executa nada ao ser escolhida (só log).

## Consequências

- MSRV 1.75 preservado: `png` 0.17 exige 1.70; TZif, evdev e
  sysfs são std puro; `wayland-client` com feature `system`
  não muda o MSRV.
- `polvo-shell` depende agora de `polvo-apps`,
  `polvo-renderer-gles`, `polvo-text` (via software) e
  `polvo-system`.
- `polvo-runner` virou CLI real (`--list`, busca, lançamento
  por id) sobre o `polvo-apps`.
- O loop principal usa `sleep` de 16 ms quando ocioso (sem
  poll no fd do Wayland); loop por poll de fds é Fase 8.
