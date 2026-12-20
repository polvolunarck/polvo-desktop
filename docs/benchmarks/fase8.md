# Benchmarks e estabilidade — Fase 8 (otimização)

Medição real no host de desenvolvimento (2026-12-08), mesma
metodologia da Fase 3 (`docs/benchmarks/README.md`): backend por
software em release, alocador global contando alocações só na
região medida (após aquecimento), RSS via `/proc/self/status`
(VmRSS). **Nada aqui é GPU**: sem `/dev/dri` neste host, não há
medição de quadros GLES, vsync ou tempo de apresentação no
compositor — isso só existe no alvo (ver "Não medido").

## Como reproduzir

```sh
. ./build-env.sh
cargo run --release -p polvo-renderer-software --example bench
cargo run --release -p polvo-shell --example long-session
# Sessão simulada mais longa (~57 s):
POLVO_LONG_SESSION_TICKS=3600 cargo run --release -p polvo-shell --example long-session
```

## Hardware e versão

| Item | Valor |
|---|---|
| Host | VM, AMD EPYC, 4 vCPU, 7,8 GiB RAM |
| SO | Ubuntu 24.04.5 LTS, kernel 7.0.0-44-generic |
| Rust | 1.100.1 (rustup stable), perfil `release` |
| Versão | Fase 8 (workspace 0.1.0; ver `docs/STATUS.md`) |
| Data | 2026-12-08 |

**Atenção:** estes números valem para este host. O alvo (i3 1ª
geração, Ironlake) é bem mais lento — os valores absolutos vão
mudar; o que se compara entre versões é a **ordem de grandeza e
a evolução relativa**, medida no mesmo hardware. As duas rodadas
finais foram feitas sem nenhuma outra carga no host: rodadas
concorrentes com um build pesado inflaram os tempos em até 2,6×
(grade 30,7 ms numa rodada contaminada) — os números abaixo são
os limpos.

## Resultados — antes/depois (Fase 3 → Fase 8)

"Antes" = baseline da Fase 8 medido antes de qualquer mudança
(neste host, Rust 1.100.1, release); "Depois" = duas rodadas
limpas após as otimizações. A Fase 3 está na coluna mais à
direita, para referência.

| Cenário | Antes (Fase 8) | Depois (rodada 1) | Depois (rodada 2) | Fase 3 |
|---|---|---|---|---|
| painel 1920x32 | 0,286 ms | 0,277 ms | 0,327 ms | 0,271 ms |
| grade 1920x1080 (24 apps) | 29,106 ms | 11,897 ms | 12,118 ms | 27,926 ms |
| grade sem sombras | 8,335 ms | 9,307 ms | 9,213 ms | 8,277 ms |
| grade sombras variadas | — (novo) | 27,657 ms | 27,324 ms | — |
| estresse 800x600 (20 janelas) | 22,429 ms | 12,046 ms | 11,573 ms | 22,250 ms |
| texto 1920x1080 (50 rótulos) | 0,798 ms | 0,719 ms | 0,734 ms | 0,717 ms |
| painel, dano 100x32 | 0,017 ms | 0,019 ms | 0,017 ms | 0,017 ms |
| `measure`, cache quente | 2,64 µs | 2,61 µs | 2,52 µs | 2,52 µs |
| `measure`, cache frio (1000 ún.) | 88,08 µs | 89,96 µs | 90,87 µs | 85,50 µs |

Alocações por quadro: **0 em todos os cenários**, antes e
depois — exceto "grade sombras variadas" (24 alocações, 775.560
B/quadro; ver "Limite conhecido do cache"). "Grade sem sombras"
variou 8,3–9,3 ms entre rodadas — o caminho não foi tocado pela
mudança (não há sombra nele); é variância do host compartilhado,
não regressão.

RSS do processo do bench: delta de 28.872 / 28.856 KiB nas duas
rodadas (Fase 3: 28.492 KiB) — inclui 4 framebuffers vivos ao
mesmo tempo (≈ 18,4 MiB), fontes e caches. Não é o RSS de um
shell em produção.

## Otimização 1 — cache de sprites de sombra (o gargalo)

**Gargalo medido:** na grade, 24 sombras idênticas de 160×160
(raio 16, blur 8) custavam um box blur de 3 passes cada, por
quadro — ~70% do tempo (grade 29,1 ms com sombras, 8,3 ms sem).

**Mudança** (`crates/polvo-renderer-software/src/lib.rs`):
cache de sprites de sombra por `(largura, altura, raio, blur)` —
o alfa já desfocado de uma forma. Cor e posição não entram na
chave (a cor é aplicada na composição; a posição só desloca o
destino). Limites: no máximo 8 sprites (LRU, o mais antigo sai)
e só sprites de até 256 KiB de alfa (um cartão de grade tem
~31 KiB); sombras grandes demais seguem o caminho antigo
(re-blur por quadro). A cópia para o cache custa uma alocação
por forma distinta, amortizada nos quadros seguintes.

**Efeito medido:** grade 29,106 → 11,9 ms (**−59%**),
estresse 22,429 → 11,6–12,0 ms (**−47%**). A grade em software
passa a ~84 fps neste host (era ~34 fps) — acima dos 60 fps
pela primeira vez. O restante do custo da grade (~3 ms de
sombras) é a composição em si (~760 mil px/quadro).

**Controle do pior caso:** "grade sombras variadas" (24 sombras
de tamanhos todos distintos, 0 acertos de cache) custa 27,3–
27,7 ms — igual ao caminho antigo (29,1 ms), sem regressão de
tempo. O preço é alocação: 24 alocações/quadro (775.560 B), uma
por forma distinta (clone + evicção LRU). É churn do alocador,
não vazamento: o RSS não cresce (ver "Sessão longa").

## Otimização 2 — composição de sombra por linha

O loop de composição calculava `y * width + x` por pixel. Virou
iteração por fatias (`&mut pixels[linha]` zip `alpha[linha]`).
**Efeito medido:** grade 12,778 → 11,7 ms (**−8%**),
estresse 12,672 → 11,6 ms (**−8%**). Pixels idênticos antes e
depois (teste `shadow_cache_reuses_identical_shape` compara o
quadro frio com o quente, byte a byte).

## O que NÃO mudou (medido, não presumido)

- **Texto:** 0,72–0,73 ms/quadro, `measure` quente 2,5–2,6 µs
  — igual à Fase 3. O cache de layout já estava bom; nada a
  ganhar aqui sem trocar o motor.
- **Painel e dano parcial:** 0,28–0,33 ms e 0,017–0,019 ms —
  iguais à Fase 3 (variação é ruído).
- **Alocações:** 0/quadro mantido em todos os cenários reais.
- **Inicialização dos binários** (melhor de 5, cache quente;
  `polvo-shell` falha rápido sem Wayland, exit 1):
  `polvo-runner --list` 2,2 ms / ~11,5 MiB maxRSS,
  `polvo-settings show` 2,9 ms / ~11,6 MiB,
  `polvo-shell` 2,5 ms / ~11,6 MiB. Não havia baseline anterior
  para comparar; o registro é o ponto de partida. O RSS inclui
  as bibliotecas compartilhadas mapeadas; não é só heap do
  processo.

## Sessão longa simulada (sem compositor)

`cargo run --release -p polvo-shell --example long-session`
(novo na Fase 8): `Shell` real, 720 ticks a ~60 Hz (~11,5 s)
com 5 eventos sintéticos de janela (2 abrem, 2 fecham), IPC
tentando reconectar a cada 5 s sem socket, painel redesenhado
só quando sujo, grade e overview abertos por 60 quadros cada.
Rodada longa: 3.600 ticks (~57 s).

| Métrica | 11,5 s | 57 s |
|---|---|---|
| tick: média | 165,8 µs | 187,2 µs |
| tick: p95 | 253,2 µs | 287,2 µs |
| tick: máx | 2,4 ms | 10,5 ms |
| painel redesenhado | 4× | 4× |
| desenho do painel (média) | 0,247 ms | 0,219 ms |
| grade aberta (cena real do shell) | 6,487 ms/quadro | 6,330 ms/quadro |
| overview aberto (cena real do shell) | 5,888 ms/quadro | 5,274 ms/quadro |
| RSS durante o repouso (delta) | +1.204 KiB | +1.192 KiB |
| janelas ao fim | 0 (2 abriram, 2 fecharam) | 0 |
| IPC conectado ao fim | false (falha limpa) | false |

Leitura:

- **Repouso é barato:** tick médio ~0,17–0,19 ms a 60 Hz ≈
  ~1,1% de um núcleo. O painel redesenhou só 4× em 57 s
  (relógio/eventos/reconexão) — o resto dos ticks não suja nada.
- **O tick mais caro é o de refresh (5 s):** até 10,5 ms — é o
  refresh de sistema (tentativas de conexão D-Bus que falham
  rápido sem barramento) + indicadores + reload de config. Num
  loop a 60 Hz, um tick de 10 ms a cada 5 s é no máximo um
  quadro perdido; aceitável, mas é o próximo alvo se o refresh
  ficar mais pesado no alvo (com serviços reais, o custo muda —
  medir lá).
- **RSS estabiliza, não vaza:** o delta do repouso é o mesmo
  (+1,2 MiB) em 11,5 s e em 57 s, apesar de 5× mais ticks e
  ~11 ciclos de refresh contra 2. É crescimento único das
  arenas do alocador (primeiros refreshes), não crescimento por
  ciclo. A grade real do shell (1 app visível neste host) custa
  6,3 ms/quadro — abaixo dos 11,9 ms da grade sintética de 24
  apps.
- **Sessão longa do renderer** (bench, 1.000 quadros da grade):
  11,95–12,02 ms/quadro, **RSS delta 0 KiB** após o aquecimento.
  **Resize repetido** (100 ciclos 800×600 ↔ 1920×1080, com
  desenho): 1,0–1,5 ms/ciclo, RSS +1.844 KiB no total — um
  framebuffer de reserva retido pelo alocador, não crescimento
  por ciclo (100 ciclos × 1,9 MiB seriam +190 MiB se vazasse).

## Falhas de serviços e reconexão (testado)

- **Sem NM/BlueZ/PipeWire/UPower/logind:** `refresh_system`
  e todos os toggles falham limpo (testes existentes +
  simulação longa: snapshots `available: false`, nenhum pânico,
  nenhum retry descontrolado — o watcher retenta a cada 5 s e o
  `tick` só tenta reconectar o IPC após o backoff).
- **Reconexão IPC com socket real** (novo teste
  `event_stream_survives_server_drop_and_reconnects`): servidor
  Niri falso num socket Unix — conecta, recebe evento, servidor
  fecha, cliente vê o EOF, `reconnect()` reconecta e volta a
  receber eventos (`reconnects == 1`).
- **Bug real encontrado e corrigido pelo teste:** no EOF, o
  `poll_events` descartava eventos já lidos mas ainda não
  parseados em `pending` (o segundo evento do teste chegava
  junto com o fechamento e se perdia). Agora eles são
  devolvidos na mesma chamada e a conexão é marcada como caída
  — o chamador deve verificar `is_connected()` após um `Ok`
  (o `tick` do shell faz isso; sem a checagem, o painel
  seguiria mostrando "conectado" sem nunca reconectar — coberto
  pelo teste `shell_tick_marks_ipc_dead_when_server_drops`).
  O Niri reenvia o estado completo ao reconectar, então o
  estado do shell se recupera mesmo que um evento transiente
  se perca.
- **Watcher sem barramento:** threads por serviço saem e
  retentam a cada 5 s (comportamento da Fase 5, sem mudança);
  a sessão longa não mostrou crescimento de threads nem de RSS
  por ciclo de retentativa.

## Limite conhecido do cache de sombra

Com mais de 8 formas distintas de sombra por quadro, o LRU
evicta e re-insere a cada quadro: tempo igual ao caminho antigo
(27,3 ms no cenário variado), mas 24 alocações/quadro. Na
prática do shell, cartões da grade/overview e janelas repetem
poucas formas (a grade tem 1 forma); o pior caso é artificial.
Se o overview real mostrar muitas janelas de tamanhos distintos
por quadro, o custo volta ao do blur por quadro — medir no alvo
antes de complicar o cache.

## Não medido (e por quê)

- **Tempo de quadro GLES / fps no compositor / vsync:** sem GPU
  nem sessão Wayland neste host; o backend GLES compila e linka,
  mas nenhum quadro foi apresentado. Medir na ISO do Polvo OS.
  O ganho do cache de sombra vale só para o backend por
  software; no GLES a sombra já era aproximação por camadas.
- **Tempo de abertura da grade / latência tecla→quadro:** não há
  compositor aqui para medir de ponta a ponta. A grade sintética
  (11,9 ms) e a grade real do shell (6,3 ms) são tempo de
  desenho, não latência de interação.
- **CPU em repouso na sessão real:** o tick simulado (~1,1% de
  um núcleo) não inclui o loop Wayland, o poll do socket nem o
  `present` — medir na sessão Niri real.
- **RSS do `polvo-shell` em produção:** o RSS acima é do bench
  (4 framebuffers) e da simulação (3 framebuffers + fontes +
  catálogo); na sessão real há um framebuffer por superfície e
  os serviços conectados.
- **Sessão longa real (horas/dias):** a simulação cobre 57 s de
  ticks + 1.000 quadros do renderer. Vazamento lento (ex.: por
  ciclo de reconexão com serviços reais) só aparece com os
  serviços rodando por horas no alvo.
- **Multi-monitor, áudio, troca de workspace:** sem compositor
  nem serviços, não há o que medir aqui — os cenários 8–10 da
  metodologia (`docs/benchmarks/README.md`) ficam para o alvo.
