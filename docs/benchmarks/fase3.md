# Benchmarks — Fase 3 (renderizador)

Primeira medição real do projeto (2026-12-08). Metodologia em
`docs/benchmarks/README.md`. **Nada aqui é GPU**: sem `/dev/dri`
neste host, não há medição de quadros GLES, vsync ou tempo de
apresentação no compositor — isso só existe no alvo (ver "Não
medido").

## Como reproduzir

```sh
cargo run --release -p polvo-renderer-software --example bench
```

O exemplo mede o backend por software com um alocador global que
conta alocações só durante a região medida (depois do
aquecimento), e RSS via `/proc/self/status` (VmRSS).

## Hardware e versão

| Item | Valor |
|---|---|
| Host | VM KVM, AMD EPYC 9D25, 4 vCPU, 7,8 GiB RAM |
| SO | Ubuntu 24.04.5 LTS, kernel 7.0.0-44-generic |
| Rust | 1.100.1 (rustup stable), perfil `release` |
| Commit | Fase 3 (workspace 0.1.0; ver `docs/STATUS.md`) |
| Data | 2026-12-08 |

**Atenção:** estes números valem para este host. O alvo (i3 1ª
geração, Ironlake) é bem mais lento — os valores absolutos vão
mudar; o que se compara entre versões é a **ordem de grandeza e
a evolução relativa**, medida no mesmo hardware.

## Resultados (release, média por quadro, após aquecimento)

| Cenário | ms/quadro | alocações/quadro | B/quadro |
|---|---|---|---|
| painel 1920x32 | 0,271 | 0 | 0 |
| grade 1920x1080 (24 apps) | 27,926 | 0 | 0 |
| grade sem sombras | 8,277 | 0 | 0 |
| estresse 800x600 (20 janelas) | 22,250 | 0 | 0 |
| texto 1920x1080 (50 rótulos) | 0,717 | 0 | 0 |
| painel, dano 100x32 | 0,017 | 0 | 0 |

Texto (motor `polvo-text`, fonte DejaVu Sans):

| Operação | tempo |
|---|---|
| `measure`, cache quente | 2,52 µs/chamada |
| `measure`, cache frio (1000 textos distintos) | 85,5 µs/chamada |

Memória (processo do bench):

| Item | valor |
|---|---|
| RSS antes | 3.048 KiB |
| RSS depois | 31.540 KiB |
| Delta | 28.492 KiB |
| framebuffer 1920x1080 ARGB | 8.100 KiB |

O delta inclui **quatro framebuffers vivos ao mesmo tempo**
(painel 1920x32 + grade 1920x1080 + estresse 800x600 + texto
1920x1080 ≈ 18,4 MiB), mais fontes mapeadas (DejaVu) e caches de
glifo/layout. Não é o RSS de um shell em produção (que teria um
framebuffer por superfície).

## Leitura dos números

- **0 alocações/quadro** em todos os cenários, após o
  aquecimento: buffers de sombra reutilizados, layout de texto
  em cache por hash (sem `String` por chamada) e dano fundido em
  buffers reutilizados. Antes da otimização do cache de layout,
  a grade alocava 24× por quadro (uma `String` por rótulo).
- **Dano parcial funciona:** redesenhar 100x32 do painel custa
  0,017 ms contra 0,271 ms do painel inteiro (16× mais rápido).
- **Sombras são o custo dominante do software:** a grade com
  sombras custa 27,9 ms; sem elas, 8,3 ms. O box blur (3 passes)
  sobre 24 sombras de 160×160 é ~70% do tempo. No GLES a sombra
  é aproximação por camadas (sem blur) — por isso o software é
  fallback, não o caminho principal.
- **A grade em software não chega a 60 fps** (27,9 ms ≈ 36 fps)
  neste host — e o alvo é mais lento. Consequência: a grade e o
  overview precisam do GLES no hardware real; o software serve
  para hardware sem aceleração, com animações mais simples.
- **Otimização medida antes/depois:** o caminho rápido de blend
  (destino opaco, sem divisão) baixou a grade de 46,8 ms para
  27,9 ms e o painel de 0,73 ms para 0,27 ms. Erro máximo de
  1 LSB por canal, coberto por teste
  (`translucent_blend_matches_reference_within_one_lsb`).

## Não medido (e por quê)

- **Tempo de quadro GLES / fps no compositor / vsync:** sem GPU
  nem sessão Wayland neste host; o backend GLES compila e linka,
  mas nenhum quadro foi apresentado. Medir na ISO do Polvo OS.
- **Tempo de abertura da grade / latência tecla→quadro:** não há
  shell (Fase 4) nem compositor aqui para medir de ponta a ponta.
- **RSS do `polvo-shell` em produção:** o binário não existe
  ainda; o RSS acima é do bench, com 4 framebuffers.
- **Consumo em repouso / CPU durante animações:** sem shell e
  sem compositor, não há "repouso" para medir.
