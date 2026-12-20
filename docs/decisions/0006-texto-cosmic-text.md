# 0006 — Texto: cosmic-text 0.14.2 (pin `=`), sem fontconfig

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 3 precisa de texto real (medida, shaping,
  rasterização de glifos) nos dois backends, sem GPU e sem sessão
  neste host, e sem quebrar o build no Debian 13 (Rust 1.85.1) nem
  o MSRV 1.75 do workspace. O motor vive em `crates/polvo-text` e
  os backends só consomem `measure`/`layout`.

## Decisão

- `cosmic-text =0.14.2`, `default-features = false`,
  `features = ["std", "swash"]`.
- 0.14.2 é a versão mais nova com `rust-version = "1.75"`
  (conferido em crates.io em 2026-12-08): 0.15.0/0.16.0/0.17.0
  exigem 1.80 (cabem no Debian 1.85.1, mas sobem o MSRV do
  workspace sem necessidade) e 0.18.0+ exige **1.89 — acima do Rust
  1.85.1 do Debian 13** e por isso está fora. O pin com `=` impede
  que um `cargo update` suba para a linha 0.18+ e quebre o alvo.
  Reavaliar o pin quando o alvo subir de toolchain.
- Dependências transitivas reais (resolvidas pelo Cargo):
  fontdb 0.16.2 (Rust 1.60), rustybuzz 0.14.1, ttf-parser 0.21,
  unicode-* — todas abaixo do MSRV. Licença: MIT OR Apache-2.0
  (compatível com o MIT do workspace).
- **Sem a feature `fontconfig` (padrão):** o fontdb escaneia os
  diretórios de fontes (`/usr/share/fonts`, `~/.fonts`, …)
  diretamente, sem linkar `libfontconfig` e sem carregar o cache
  do fontconfig. Menos uma dependência de sistema, menos memória
  na inicialização. A contrapartida é que a seleção de fontes
  segue a ordem dos diretórios, não as regras do fontconfig
  (alias, `sans-serif` → DejaVu Sans na prática do Debian).
- **Com `swash`:** rasterização de glifos (máscara de alfa e
  emoji colorido). Sem ela, o motor só mediria.
- `FontSystem::new()` na construção do motor; falha limpa
  (`Error::Renderer`) quando nenhuma fonte existe no sistema — o
  backend por software continua sem texto (avisa por log) e o
  shell decide; nunca pânico por falta de fonte.
- Cache de layout em `polvo-text` (cap 256 entradas, limpa tudo
  ao estourar) + `SwashCache` interno do cosmic-text: rótulos
  repetidos do shell não re-fazem shaping nem rasterização.

## Alternativas avaliadas e rejeitadas

- `ab_glyph` 0.2.32 (leve, sem shaping): sem shaping, sem bidi,
  sem quebra de linha e sem fallback entre fontes — o shell
  teria de reimplementar layout e fallback; menos correto por
  mais código próprio. Guardado como plano B se o cosmic-text
  pesar demais no alvo (ver "Custo" abaixo).
- `fontdue` 0.9.5: sem shaping e sem manutenção ativa relevante;
  depende de `rayon` (pool de threads — peso indesejado num shell
  leve).
- `rustybuzz` + `ttf-parser` diretos: reimplementar o que o
  cosmic-text já faz (fallback, cache, layout, `Buffer::draw`) —
  sem ganho.
- cosmic-text 0.17.0 (Rust 1.80, stack harfrust/skrifa): cabe no
  Debian 1.85.1, mas exige subir o MSRV do workspace para 1.80 e
  troca o shaper (harfrust) sem benefício medido para texto de
  interface em pt-BR. Reavaliar se 0.14.2 ficar sem manutenção
  de segurança.

## Custo (medido neste host, ver `docs/benchmarks/fase3.md`)

- `measure` com cache quente: ordem de microssegundos por
  chamada (valor exato no relatório de benchmarks).
- Memória: o fontdb com a feature `memmap` (via `std`) mapeia os
  arquivos de fonte em vez de copiá-los; o RSS cresce só com as
  páginas tocadas. O `FontSystem` carrega metadados de todas as
  fontes do sistema na inicialização — no alvo (poucas fontes)
  isso é pequeno; em hosts com centenas de fontes, medir de novo
  na Fase 8. Se o custo se confirmar alto, o plano é carregar só
  a família pedida (`FontSystem::new_with_fonts` com 1–2 arquivos).

## Consequência

- Texto real (medida + desenho) funciona no backend por software
  **neste host** (fonte DejaVu presente) e está provado por
  testes (`polvo-text`, `polvo-renderer-software`).
- No GLES, os glifos vão para o atlas de alfa (máscara) ou para
  textura RGBA própria (emoji colorido); o caminho de upload está
  implementado, mas **não provado desenhando** sem GPU (ver
  `docs/STATUS.md`).
- O alvo precisa de fontes instaladas (ex.: `fonts-dejavu`);
  sem elas, o shell sobe sem texto e registra o motivo — item de
  verificação do empacotamento (Fase 9).
