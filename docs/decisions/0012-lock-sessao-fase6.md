# 0012 — Bloqueio e sessão via logind (+ logout pelo Niri) — Fase 6

- Data: 2026-12-08
- Estado: aceita
- Contexto: a Fase 6 pede tela de bloqueio própria e gerenciamento
  de sessão (ciclo de vida, logout/bloqueio quando suportado).
  Regras do projeto: nunca autenticação simulada, nunca senha em
  texto puro, nunca reinventar auth — o mecanismo é o do sistema.

## Decisão

- `polvo-session::logind` (nova dependência do crate: `zbus`, já no
  workspace; nada de FFI novo): cliente fino do
  `org.freedesktop.login1` over D-Bus (barramento do sistema).
  - `LogindSession::current()` resolve a sessão do processo
    (`Manager.GetSessionByPID(0)`); `from_address` existe para os
    testes com barramento privado.
  - `lock()` → `Session.Lock()`; `unlock()` → `Session.Unlock()`;
    `terminate()` → `Session.Terminate()`; `is_locked()` lê a
    propriedade `LockedHint`; `info()` lê `Id`/`State`/`Active`/
    `LockedHint`/`Type`/`Class` (`State` mapeado para
    `SessionState::{Active, Online, Closing, Unknown}`).
  - Sem logind ou sem barramento do sistema, tudo falha com
    `Error::Dbus` claro — nunca sessão inventada.
- Tela de bloqueio (`polvo-shell`, overlay `LockScreen`): relógio,
  "Sessão bloqueada", Enter/clique para desbloquear.
  - `lock_session()`: chama `Lock()` e **só** abre a tela quando o
    logind confirma; sem logind, registra o erro nas configurações
    rápidas e não abre a tela (não finge bloqueio).
  - `unlock_session()`: chama `Unlock()`; sucesso fecha a tela,
    recusa do logind mantém a tela com o erro real. A autorização
    é do sistema (logind/PAM + agente): o Polvo **nunca recebe,
    armazena ou simula senha**, e não implementa PAM.
  - Ressalva honesta: o `Unlock()` do logind exige que o chamador
    esteja autorizado pelo sistema; se o agente de autenticação
    não estiver presente na sessão, o desbloqueio é recusado e a
    tela fica bloqueada com o erro — comportamento correto, a ser
    provado no alvo (ver "Não provado").
- Logout: o caminho principal é o IPC do Niri — nova variante
  `polvo_ipc::Action::Quit { skip_confirmation: bool }`, conferida
  no `niri-ipc` 25.2.0/26.x (`{"Action":{"Quit":
  {"skip_confirmation":false}}}`); o shell usa
  `skip_confirmation: false` (o Niri pede a confirmação dele).
  `LogindSession::terminate()` é o fallback quando não há Niri.
  Sem Niri e sem logind, o logout falha com erro — nunca encerra
  nada por conta própria.

## Consequências

- Testes: mocks de Manager + Session no barramento privado
  (`Lock`/`Unlock` mudam o `LockedHint` guardado num `Mutex<bool>`
  lido pelo teste; `info()`; falha limpa sem barramento).
  Duas structs de mock (o zbus não aceita duas interfaces no mesmo
  tipo — erro `E0119` encontrado ao tentar).
- **Não provado aqui:** sem barramento do sistema e sem logind
  neste host, `lock()`/`unlock()`/`terminate()` nunca falaram com
  o logind real. Em particular, o fluxo completo (bloquear →
  tela → desbloquear via agente do sistema) só será provado na
  sessão real do alvo; a recusa do `Unlock()` sem agente é o
  comportamento esperado, não um bug a "corrigir" com auth própria.
- O Polvo OS 0.1 já tem `swaylock` no `config.kdl`; a tela própria
  convive com ele como overlay do shell — a integração (quem
  bloqueia primeiro, o que o `swaylock` faz quando o logind emite
  `Lock`) é decisão de empacotamento do Polvo OS.
