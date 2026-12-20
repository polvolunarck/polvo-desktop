# 0011 — Central de notificações (org.freedesktop.Notifications) — Fase 6

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 6 pede uma central de notificações: receber,
  exibir, histórico, fechar, ações e agrupamento. O protocolo é o
  freedesktop `org.freedesktop.Notifications` over D-Bus (barramento
  da sessão). O shell já tinha o `polvo-system` com zbus 4.4.0
  (ADR 0009) e o padrão de testes com barramento privado + mocks.

## Decisão

- `polvo-system::notifications`: modelo puro `NotificationCenter`
  (adicionar com `replaces_id`, fechar, limpar, histórico com cap
  de 50, agrupamento por app com `counts_by_app`) + servidor D-Bus
  `NotificationService` servindo a interface
  `org.freedesktop.Notifications` no barramento da sessão.
  - Métodos: `Notify` (8 args da spec), `CloseNotification`,
    `GetCapabilities` (`actions`, `body`, `icon-static`,
    `persistence` — sem `body-markup`: o corpo é exibido como texto
    puro, sem interpretar marcação), `GetServerInformation`
    (`Polvo Desktop`, spec `1.2`).
  - Sinais: `NotificationClosed` (motivos 1 expirou, 2 dispensada
    pelo usuário, 3 fechada por `CloseNotification`) e
    `ActionInvoked`. A emissão usa o padrão documentado do zbus
    4.4 blocking: método de sinal `async fn` com `#[zbus(signal)]`
    + `InterfaceRef::signal_context()` + `zbus::block_on`, a partir
    da thread do servidor, que consome um `mpsc` interno (o handler
    D-Bus só enfileira — ele não tem o `SignalContext`).
  - O centro é compartilhado por `Arc<Mutex<NotificationCenter>>`
    entre o servidor e o shell: o overlay lê o mesmo centro que o
    servidor escreve. `invoke_action` (o usuário escolheu uma ação
    na central) fecha localmente, enfileira `ActionInvoked` e
    `NotificationClosed` (motivo 2); sem servidor rodando, falha
    honesto e **não** muda nada localmente (a ação não foi entregue
    ao app, então não há o que "confirmar").
  - Expiração (`expire_timeout`): a central **não** expira sozinha
    (capacidade `persistence` — fica até ser dispensada). O
    `expire_timeout` é guardado na notificação, sem efeito.
- O shell (`polvo-shell::notifications`): overlay `Notifications`
  (mais recentes primeiro, até 2 botões de ação por linha com
  largura fixa para o hit-test não precisar de renderer, "Limpar",
  clique na linha dispensa). O `run()` sobe o servidor numa thread
  (`start_notification_server`); se o nome já tem dono ou não há
  barramento da sessão, só registra — a central fica local.
- Sem dependência nova: só zbus (já no workspace) + std.

## Consequências

- Testes: modelo puro (ids, replace, cap, agrupamento, ações) +
  servidor no barramento privado (Notify/Close/Capabilities/Info,
  sinal `NotificationClosed` recebido por proxy com timeout de 5 s
  para o teste nunca travar, e o round-trip `invoke_action` →
  sinal `ActionInvoked`).
- **Conflito com o mako no alvo:** o Polvo OS 0.1 roda o
  `mako-notifier`, que já é dono de `org.freedesktop.Notifications`
  na sessão. Nosso servidor só assume o nome se o mako não estiver
  rodando — com ele ativo, o `serve()` falha com erro claro e a
  central fica vazia (as notificações dos apps vão para o mako).
  Trocar o mako pela nossa central é decisão de empacotamento
  (Polvo OS), não desta fase. O modelo, o servidor e o overlay são
  reais e provados contra mocks/barramento privado; a integração
  com apps reais no alvo depende dessa decisão.
- **Não provado aqui:** nenhuma notificação real de app (sem
  sessão/barramento aqui); a expiração automática não existe por
  desenho (ver acima).
