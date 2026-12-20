# 0009 — D-Bus da Fase 5: zbus 4.4.0 (pin `=`), API blocking, eventos por sinais

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 5 integra NetworkManager, BlueZ, UPower e
  Polkit — todos falam D-Bus (barramento do sistema, exceto o
  Polkit, que também é sistema). O shell tem loop síncrono e
  precisa de: falha limpa quando o barramento ou o serviço não
  existe (o alvo pode não ter Bluetooth, bateria ou NM), eventos
  sem polling constante e nenhuma senha armazenada.

## Decisão

- `zbus =4.4.0`, features padrão (`async-io`).
  - 4.4.0 é a última linha 4.x; `rust-version = "1.75"`
    (conferido em crates.io em 2026-12-08), MIT, puro Rust, sem
    libdbus. O pin com `=` impede que um `cargo update` suba
    para 5.x/6.x: a 5.x exige Rust 2024 (1.85+) e a 6.x declara
    MSRV 1.89 — acima do Rust 1.85.1 do Debian 13 e acima do
    MSRV 1.75 do workspace. Reavaliar o pin quando o alvo subir
    de toolchain.
  - API **blocking** (`zbus::blocking::Connection`,
    `zbus::blocking::Proxy`): o loop do shell é síncrono; a API
    blocking envolve o runtime async-interno (`async-io`) sem
    expor executor ao shell. Sem `tokio` (peso e runtime próprio
    num shell leve).
- Alternativas avaliadas e rejeitadas:
  - `dbus` 0.9 (dbus-rs): liga `libdbus` por FFI (biblioteca
    considerada legada pelo próprio freedesktop), API de baixo
    nível, manutenção em modo de sustentação. O zbus é o padrão
    atual do ecossistema (usado por GNOME/ferramentas Rust) e
    puro Rust — menos `unsafe` próprio, menos dependência de
    sistema.
  - FFI cru ao libdbus (`extern "C"` manual): mesmo problema do
    EGL (ADR 0007) — reimplementar o que uma crate revisada já
    faz, sem ganho.
  - Falar o protocolo D-Bus na mão sobre o socket: reinventar
    autenticação SASL, marshalling e match rules; fora de
    questão.
- Arquitetura (`crates/polvo-system`):
  - `dbus.rs`: `SystemBus` (conexão blocking: `system()`,
    `session()`, `address()` para testes com barramento
    privado), `has_owner(nome)` via `org.freedesktop.DBus`
    (`NameHasOwner`) e `proxy(destino, caminho, interface)`.
    Erros do zbus viram `Error::Dbus(String)` — o `polvo-core`
    continua sem depender de D-Bus (nada de `#[from]
    zbus::Error` lá).
  - Cada serviço (`network.rs`, `bluetooth.rs`, `power.rs`,
    `polkit.rs`) tem: modelos puros + funções de parse
    testáveis sem barramento; um cliente fino sobre `SystemBus`;
    e um `snapshot()` que nunca falha — serviço ausente vira
    `available: false` (`Unavailable` no painel), nunca pânico.
  - `watcher.rs`: uma thread por serviço (NM, UPower, BlueZ)
    bloqueada em `PropertiesChanged` /
    `InterfacesAdded|Removed` (streams do zbus); cada evento
    vira `SystemEvent` num `mpsc` + um byte num self-pipe, para
    o loop principal acordar por `poll()` sem consultar os
    serviços. Sem serviço, a thread sai (ou retenta com backoff
    de 5 s, como o IPC do Niri); sem barramento, o watcher nem
    inicia as threads.
- Polkit (`polkit.rs`): `CheckAuthorization` na autoridade
  `org.freedesktop.PolicyKit1` com subject
  `("system-bus-name", {"name": <unique name da conexão>})` e
  flag `AllowUserInteraction` quando o chamador pede. A
  autenticação (senha/biometria) acontece no agente do sistema,
  fora do processo; o Polvo **nunca recebe, armazena ou simula
  senha**. Sem autoridade ou com erro, a resposta é negar
  (fail closed), nunca autorizar por padrão.

## Consequências

- MSRV 1.75 preservado (zbus 4.4.0 exige 1.75).
- Testes: parse puro sem barramento; barramento privado real
  (`dbus-daemon --session --print-address`, binário presente
  neste host e no Debian) com serviços mock servidos pelo
  próprio zbus (`Builder::serve_at` + `#[zbus::interface]`)
  para NM/UPower/BlueZ/Polkit; e o caso "serviço ausente" no
  mesmo barramento privado (o `NameHasOwner` retorna falso e o
  snapshot é `Unavailable`).
- O que **não** é provado aqui: nenhum serviço real existe
  neste host (sem barramento do sistema rodando, sem NM, sem
  BlueZ, sem UPower) — a integração com os serviços reais só
  será provada na ISO do Polvo OS / hardware real. Os mocks
  provam o fio (chamadas, propriedades, sinais) e o parse;
  não provam que o NM/BlueZ real responde igual — as
  interfaces foram conferidas contra a especificação
  freedesktop (ver cada módulo).
- PipeWire **não** usa D-Bus (protocolo nativo; ver ADR 0010):
  o `bus_name(Service::PipeWire)` da Fase 1 estava errado
  (apontava o portal de desktop) e foi corrigido para `None`
  nesta fase.
