# 0014 — Escalas fracionárias, multi-monitor e suspensão — Fase 7

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 7 (compatibilidade) pediu verificar o que é
  testável sem sessão Wayland e corrigir o corrigível aqui. A
  auditoria do código achou 4 lacunas reais na área de escala /
  multi-monitor, todas corrigíveis sem sessão (lógica pura +
  protocolo, com testes de máquina de estado):
  1. `create_layer_surface` escolhia a saída com
     `output_proxies.values().next()` — ordem arbitrária do
     `HashMap`, que podia divergir da saída usada para escala e
     tamanho (`outputs_sorted().first()`).
  2. Escala fracionária não existia: `OutputInfo.scale` é inteiro
     (`wl_output` só anuncia inteiros) e o shell usava só ele —
     em saída 1.5x o painel seria desenhado em 1x ou 2x (borrado
     ou grande demais).
  3. Sem viewporter e sem `set_buffer_scale`, o buffer em px
     físicos seria exibido no tamanho físico — em saída HiDPI
     inteira (2x) o painel teria o dobro da largura lógica.
  4. A escala era fixada na criação da superfície e nunca
     re-lida: mover a superfície para outra saída (ou o
     `preferred_scale` chegar depois) não redesenhava nada.
  5. `Renderer::logical_size` usava `scale_factor().max(1.0)` —
     escalas < 1 (o Niri aceita, ex. 0.5) davam tamanho lógico
     errado.

## Decisão

- Escala fracionária via `wp_fractional_scale_v1` (staging) +
  `wp_viewporter` (estável), ambos já no `wayland-protocols`
  0.32.9 — só faltava a feature `staging` no workspace (nenhuma
  dependência nova, nenhuma versão nova). O Niri anuncia os dois
  desde 0.1.7 (conferido: wayland.app lista `niri 26.04` com
  `wp_fractional_scale_v1` v1; o Polvo OS usa Niri 26.04+1.2).
  - `GlobalKind` ganha `FractionalScaleManager` e `Viewporter`;
    o registry faz o bind dos dois.
  - `Client::create_layer_surface`: com manager **e** viewporter,
    cria `wp_fractional_scale_v1` + `wp_viewport` para a
    superfície; o evento `preferred_scale` (unidades de 1/120)
    é guardado (`note_preferred_scale`, 0 ignorado, limitado a
    [0.25, 8.0]); o handler de `configure` chama
    `viewport.set_destination(largura_lógica, altura_lógica)`.
    Sem os dois, fallback inteiro: `surface.set_buffer_scale`
    com a escala da primeira saída.
  - `Client::effective_scale()`: a fracionária preferida só vale
    com o caminho fracionário ativo (os dois objetos criados) —
    sem viewporter o buffer não seria mapeado e a fracionária
    seria exibida errada; senão a inteira da primeira saída;
    senão 1.0. A decisão pura vive em `pick_effective_scale`
    (testável sem compositor; os proxies não existem sem
    conexão).
  - `Client::close_layer_surface` destrói escala/viewport antes
    da superfície.
- Saída primária determinística: `primary_output_id()` (menor
  nome de registry) e `primary_output_proxy()`, a mesma saída
  usada para escala e tamanho — fim da divergência do `HashMap`.
- `Renderer` ganha `set_scale_factor(&mut self, scale: f32)`
  (padrão: sem efeito; implementado no software e no GLES; o
  `Box<dyn Renderer>` repassa). O método inerente de mesmo nome
  do `SoftwareRenderer` foi removido (sombreava o do trait; os
  dois únicos chamadores já importam o trait). `resize` não toca
  na escala em nenhum backend.
- `Surface` (shell): `create` usa `client.effective_scale()`;
  `resize_if_needed` re-lê a escala efetiva a cada iteração e,
  se mudou, aplica no renderizador e força o redesenho — mesmo
  sem mudança de tamanho lógico.
- `logical_size` corrigido: o guarda contra divisão por zero
  agora é `s > 0.0 ? s : 1.0` em vez de `max(1.0)`, então escalas
  < 1 funcionam.
- O que NÃO foi implementado (registrado, não fingido):
  - Área de transferência (`wl_data_device_manager`): nenhum
    código, nenhum binário `wl-copy`/`wl-paste` neste host.
    Depende de `wl_data_device` no cliente + `wl-clipboard` no
    alvo (ou portal) — trabalho futuro, fora da Fase 7.
  - Arrastar e soltar: idem — nenhum código; o shell não tem
    `wl_data_device` nem `wl_data_source`.
  - XDG Desktop Portal: nenhum binário/serviço neste host
    (`xdg-desktop-portal*` ausente, sem `.service` no D-Bus) e
    nenhum código no projeto; no alvo, o portal é do sistema
    (pacote `xdg-desktop-portal-gtk`), não do Polvo Desktop —
    a integração (ex.: abrir arquivos, captura de tela) é
    trabalho futuro.
  - Suspensão/retomada: nenhum código escuta
    `PrepareForSleep` do logind e nada inibe suspensão; o
    `polvo-session::logind` só cobre lock/unlock/terminate/info.
    Neste host nem `/sys/power` existe (VM sem suporte a
    suspender). Comportamento esperado no alvo: ao retomar, o
    compositor re-emite `configure` e o shell redesenha via
    `resize_if_needed`; a reconexão Wayland/Niri após suspender
    é pendente de prova no alvo.
  - XWayland: nenhum binário neste host; o shell classifica
    `xdg_wm_base` mas não o usa (o shell não gerencia janelas
    de apps — só as lança). Apps X11 no alvo dependem do Niri +
    `xwayland-satellite` do Polvo OS 0.1; nada a testar aqui.

## Consequências

- Testes novos (6): conversão 1/120 (1.0/1.25/1.5/2.0, zero
  ignorado, teto 8.0), saída primária = menor id, ramos de
  `pick_effective_scale` (fracionária sem caminho ativo não
  vale; com caminho ativo vence; sem preferida cai na inteira),
  fallback de `effective_scale` no estado, escala fracionária
  e sub-1.0 no software + `resize` preservando escala. Total:
  267 testes (era 261).
- **Não provado aqui:** nenhum evento `preferred_scale` real
  chegou (sem compositor); o `set_destination` e o
  `set_buffer_scale` nunca foram executados contra um
  compositor; multi-monitor real (2 saídas, escalas diferentes)
  e a troca de saída em tempo de execução só serão provados na
  ISO do Polvo OS / hardware com Niri. O que os testes provam é
  a máquina de estado e a decisão de escala, não o fio.
- Sem dependência nova: só a feature `staging` do
  `wayland-protocols` 0.32.9 (já pinado com `=`); MSRV 1.75
  preservado; build+teste+clippy verificados com Rust 1.85.1.
