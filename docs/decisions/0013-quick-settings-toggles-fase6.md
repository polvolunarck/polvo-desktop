# 0013 — Configurações rápidas com toggles + polvo-settings + temas — Fase 6

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 5 deixou as configurações rápidas somente
  leitura ("toggles são Fase 6") e o `polvo-settings` como stub
  honesto. A Fase 6 pede: toggles funcionais, app de configurações
  real (tema, favoritos, rede, áudio, energia, aparência),
  brilho quando suportado, modo escuro e perfil de energia.

## Decisão

- Toggles no shell (`polvo-shell::quick_settings`, modelo puro +
  cena + hit-test com geometria compartilhada):
  - Wi-Fi → `NetworkManager::set_wireless_enabled` (novo na Fase 6;
    `set_property("WirelessEnabled")`, mesmo padrão do `set_powered`
    do BlueZ); Bluetooth → `BlueZ::set_powered` (já existia);
    Volume/Mudo → `Audio::set_volume`/`set_mute` no sink padrão
    (Fase 5); Perfil de energia → `Power::set_profile` com ciclo
    balanced → power-saver → performance → balanced.
  - Cada ação executa de verdade e registra o resultado em
    `quick_status` (sucesso ou o erro real); sem serviço, a ação
    falha com a mensagem — a linha mostra "indisponível (motivo)"
    e o hit-test não dispara (nunca toggle falso).
  - Brilho → novo `polvo-system::brightness` (sysfs
    `/sys/class/backlight`: primeiro dispositivo com
    `max_brightness > 0`; nível `brightness/max`; escrita com
    erro do SO devolvido — sem permissão, falha claro). Stepper
    −/+ de 10%. Sem backlight, a linha é "indisponível (sem
    backlight)" — o caso deste host.
  - Modo escuro → troca `config.theme`, persiste no TOML e aplica
    o tema ao vivo (painel/dock/overlay redesenham).
- `polvo-settings` virou CLI real (sem GUI — não há sessão para
  testar uma aqui, e o lado scriptável é o testável): `show`,
  `status`, `set theme|accent|animations|panel-height|dock-size|
  show-seconds`, `favorites list|add|remove` (só aceita id que
  existe no catálogo real), `wifi|bluetooth|volume|mute|
  power-profile|brightness`, `lock`, `logout`. Saídas: 0 ok,
  1 erro de execução, 2 erro de uso. Reutiliza `polvo-config`,
  `polvo-apps`, `polvo-system`, `polvo-session` e `polvo-ipc` —
  nenhuma lógica duplicada, nenhuma dependência nova.
- Aparência (`polvo-config`, novos campos com leitores reais):
  `show_seconds` (painel), `dock_size` 32–128 (dock; a altura é da
  superfície layer-shell), `accent` teal|purple|orange|blue
  (`Theme::from_config`, com variante mais escura no tema claro
  para manter contraste). Regra do projeto mantida: campo sem
  leitor não entra.
- Config ao vivo: o shell re-lê o `config.toml` a cada 5 s quando
  o conteúdo muda (`maybe_reload_config` + `apply_config_text`) e
  aplica tema/segundos sem reiniciar; altura de painel/dock só
  vale no próximo início (a superfície já foi criada) e o shell
  registra isso no log (o `polvo-settings` também avisa).

## Consequências

- Testes: toggle no mock NM (`WirelessEnabled` gravável com
  `Arc<AtomicBool>`), brilho com sysfs falso (incl. pular
  dispositivo inválido — bug real achado pelo clippy:
  `never_loop`, o `?` abortava no primeiro dispositivo sem max),
  linhas/hit-test/ciclo de perfil, ações do shell falhando limpo
  sem serviços, reload de config ao vivo, CLI com HOME temporário
  (persistência, favoritos, e o caminho de erro de cada ação sem
  serviço).
- **Não provado aqui:** nenhum toggle falou com o serviço real
  (sem NM/BlueZ/PipeWire/UPower/logind neste host); brilho nunca
  escreveu num backlight real; o reload ao vivo só foi provado
  por `apply_config_text` (o relógio de 5 s é o do `tick`, não
  acelerado em teste). Tudo isso só será provado na ISO do Polvo
  OS / hardware real.
- Sem dependência nova no workspace: `zbus` foi para o
  `polvo-session` (logind); o resto reusa o que já existia.
