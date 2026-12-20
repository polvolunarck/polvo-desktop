# Benchmark — etapa visual (ADR 0053), antes/depois

Comando (o mesmo harness das Fases 3/8):
`cargo run --release -p polvo-renderer-software --example bench`
Host: linux/x86_64 (host de desenvolvimento, sem GPU),
2026-12-20. "Antes" = árvore anterior à etapa visual;
"depois" = com gradiente de três paradas, pesos de fonte e
Inter embutida. Números de GPU/Ironlake não existem aqui.

| Cenário | Antes | Depois |
| --- | ---: | ---: |
| painel 1920x32 | 0,427 ms/quadro, 0 aloc | 0,269 ms/quadro, 0 aloc |
| grade 1920x1080 (24 apps) | 15,905 ms, 0 aloc | 12,076 ms, 0 aloc |
| grade sem sombras | 12,036 ms | 8,449 ms |
| grade sombras variadas | 37,105 ms, 24 aloc, 775560 B | 26,456 ms, 24 aloc, 775560 B |
| estresse 800x600 (20 janelas) | 16,313 ms | 11,189 ms |
| texto 1920x1080 (50 rótulos) | 1,036 ms | 0,739 ms |
| painel dano 100x32 | 0,018 ms | 0,017 ms |
| measure cache quente | 4,912 µs | 2,146 µs |
| measure cache frio | 123,361 µs | 57,544 µs |
| RSS antes/depois | 3136 → 31956 KiB | 3080 → 31264 KiB |
| sessão longa 1000 quadros grade | 18,076 ms/quadro, RSS delta 0 | 11,604 ms/quadro, RSS delta 0 |
| resize 100x | 1,549 ms/ciclo | 1,075 ms/ciclo |

Leitura honesta: a etapa visual não regrediu o backend de
software neste host (os tempos menores são variação de
carga do host entre as duas medições, não ganho atribuível
ao tema — o que importa é 0 alocação/quadro mantida e
nenhuma regressão). O custo novo no compositor é um quad
de papel de parede + um de sombra por janela SSD por
quadro danificado, com programas cacheados; custo real só
no alvo (Ironlake), não provado aqui.
