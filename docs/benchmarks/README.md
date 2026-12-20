# Benchmarks — metodologia (Fase 8)

Resultados existentes:

- **Fase 3** (renderizador por software, sem GPU):
  `docs/benchmarks/fase3.md` — tempo por quadro, alocações e RSS
  do backend por software, medidos com
  `cargo run --release -p polvo-renderer-software --example bench`.
  Nenhum número de GPU existe ainda (ver o próprio documento).
- **Etapa visual** (ADR 0053):
  `docs/benchmarks/visual.md` — antes/depois do tema do
  mockup no mesmo harness de software.
- **Fase 8** (otimização e estabilidade):
  `docs/benchmarks/fase8.md` — antes/depois da Fase 3, cache de
  sombra, sessão longa simulada, startup dos binários e
  reconexão IPC. Números de GPU/sessão real continuam só no alvo.

Quando a Fase 8 chegar, medir e registrar aqui, por versão, no
hardware alvo (i3 1ª geração / Ironlake) e no host de
desenvolvimento.

## Métricas

- RAM RSS e PSS (por processo: `polvo-shell` e cada app).
- CPU em repouso e durante animações.
- Tempo de inicialização (até o primeiro quadro do painel).
- Latência de interação (tecla/clique → quadro).
- Quadros perdidos e tempo de renderização por quadro.
- Vazamentos de memória (sessão longa).

## Cenários

1. Desktop parado. 2. Painel superior ativo. 3. Dock aberto.
4. Overview aberto. 5. Grade de aplicativos aberta. 6. Busca em
funcionamento. 7. Várias janelas abertas. 8. Alternância entre
workspaces. 9. Reprodução de áudio. 10. Múltiplos monitores.

## Regras

- Medir antes e depois de cada otimização; sem medição, sem
  otimização.
- Registrar comando exato, versão, hardware e data de cada medição.
- Comparar versões na mesma máquina e no mesmo cenário.
