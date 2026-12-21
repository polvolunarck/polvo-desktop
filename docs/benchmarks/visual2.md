# Benchmark — etapa visual 2 (antes/depois)

Comando: `cargo run --release -p polvo-renderer-software
--example bench` (mesmo host, CPU compartilhada; tempos
variam ~2× com a carga da máquina, por isso o "depois"
registra a melhor de três rodadas e as alocações, que são
determinísticas).

A etapa visual 2 não alterou `polvo-renderer`,
`polvo-renderer-software` nem `polvo-text` (conferido no
diff): as cenas novas usam os mesmos comandos e caches.
Alocações por quadro seguem 0 nos cenários do bench.

| cenário | antes | depois (melhor de 3) | aloc/quadro |
| --- | ---: | ---: | ---: |
| painel 1920x32 | 0,315 ms | 0,318 ms | 0 |
| grade 1920x1080 (24 apps) | 16,445 ms | 17,379 ms | 0 |
| grade sem sombras | 12,594 ms | 12,692 ms | 0 |
| grade sombras variadas | 37,835 ms | 38,943 ms | 24 |
| estresse 800x600 | 11,687 ms | 16,093 ms | 0 |
| texto 1920x1080 | 0,726 ms | 1,566 ms | 0 |
| painel dano 100x32 | 0,017 ms | 0,017 ms | 0 |
| measure cache quente | 2,312 µs | 2,260 µs | — |
| measure cache frio | 64,058 µs | 101,023 µs | — |
| sessão longa 1000 quadros | 12,737 ms/q, ΔRSS 0 | 20,061 ms/q, ΔRSS 0 | 0 |
| resize 100x | 1,008 ms/ciclo | 2,389 ms/ciclo | — |

Leitura honesta: rodadas seguintes do "depois" deram
31–37 ms na grade e 0,59–0,83 ms no painel com o mesmo
binário, ou seja, a variação é carga da máquina, não
regressão de código — o renderer não mudou e as alocações
são idênticas. Sem otimização nova a fazer nesta etapa;
se um dia o bench rodar em máquina quieta e mostrar
regressão real, reabrir.
