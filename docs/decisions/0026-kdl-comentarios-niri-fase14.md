# 0026 — Config do Niri no pacote: comentários `#` não são KDL (Fase 14)

Data: 2026-12-09. Estado: aceito.

## Contexto

O polvo-shell não subia sob o Niri na VM (pendência das
Fases 2–4, investigada na tarefa 5 da Fase 14). Dois sintomas
independentes foram encontrados; este ADR registra o primeiro
(bug nosso, de empacotamento). O segundo (Niri sem saídas na
VM) está no ADR 0027.

## Decisão

Trocar `#` por `//` nos comentários de
`packaging/session/niri-polvo.kdl` (linhas 98–101) e
reconstruir o `.deb`.

## Evidência

- O `~/.xsession-errors` do guest mostrava o erro de parse do
  Niri em `niri-polvo.kdl:97/98` ("identifiers cannot be used
  as arguments", "unexpected identifier", apontando
  `# nm-applet (menu de Wi-Fi)...`). KDL não aceita `#`.
- Com o erro, o Niri caía para a config padrão: `pgrep` na
  sessão mostrava só o `niri` (pid 1402) — nenhum
  `spawn-at-startup` rodava (nem polvo-shell, waybar, mako,
  swaybg ou nm-applet). A config skel da ISO
  (`~/.config/niri/config.kdl`, comentários `//`) não tem
  spawn do polvo-shell.
- O bug existe desde a Fase 9 (o arquivo foi empacotado com
  `#` desde então).

## Verificação na VM (Ciclo 2, 2026-12-09 17:20 -03)

Após instalar o `.deb` corrigido (7.925.660 bytes, SHA256
`deb23531…`) e reiniciar o LightDM:
- O Niri carregou a config (`loaded config from
  "/usr/share/polvo-desktop/niri-polvo.kdl"`), sem erro de
  parse no `.xsession-errors`.
- O `spawn-at-startup` rodou: `swaybg` (1672), `mako`
  (1678), `nm-applet` (1680) vivos; o shell spawnado morreu
  em "painel fechado" (2 warnings "no output" às 17:20:19/20
  — causa 2, ADR 0027).
- Evidência: `docs/evidence/fase14/c2/f14-niri.log` (186
  linhas) e `c1/DIAGNOSIS.md`.

## Consequências

- O `.deb` passa a trazer a config válida; nada muda no
  comportamento do shell nem na sessão padrão.
- O shell sair ao fechar o painel é por desenho (superfícies
  principais fechadas = fim do shell); aguardar/re-tentar
  saídas é robustez futura, não a causa deste bug.
- Lição de processo: a config do Niri no pacote precisa de
  validação no host (o `niri validate` não roda aqui sem o
  binário; ao menos um `grep '^#'` no empacotamento teria
  pego isto na Fase 9).
