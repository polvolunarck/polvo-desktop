# 0019 — Migração do shell: trait `WindowManager` (Fase 10)

- Data: 2026-12-09
- Estado: aceita (abstração implementada; shell NÃO reescrito)
- Contexto: o `polvo-shell` (Fase 4) fala com o compositor só
  pelo `polvo-ipc` (socket do Niri). Para o shell rodar sobre
  o compositor próprio sem reescrever shell/renderer/serviços,
  o acoplamento ao Niri precisa de um ponto único de troca.

## Acoplamentos atuais ao Niri/IPC (levantamento completo)

Levantado por busca no código em 2026-12-09; nada fora desta
lista usa o Niri:

1. `polvo-shell/src/shell.rs` — `Shell.niri: NiriClient`
   (campo privado); `connect_niri()` (conecta o event
   stream), `niri_connected()` (`is_connected()`),
   `tick()` (`poll_events()` + `reconnect()` com backoff de
   5 s, Fase 8), `apply_event` (aplica `polvo_ipc::Event` ao
   estado: janelas/workspaces/foco).
2. `polvo-shell/src/shell.rs` — ações por função livre
   `polvo_ipc::send_action(&Action::...)`: `focus_window`
   (`FocusWindow`), `close_window` (`CloseWindow`),
   `focus_workspace` (`FocusWorkspace` por índice),
   `move_window_to_workspace` (`MoveWindowToWorkspace`),
   `logout` (`Quit { skip_confirmation: false }`).
3. Tipos do `polvo-ipc` usados como modelo de dados do
   shell: `Window`/`Workspace`/`Event`/`WorkspaceReference`
   (em `shell.rs`, `dock.rs`, `overview.rs`, `shell_run.rs`).
   Estes tipos são **do protocolo Niri** (tagging externo,
   Fase 4) — o shell os trata como "janela/workspace/evento"
   genéricos, mas os nomes dos campos (`workspace_id`,
   `is_floating`, `idx`) são do Niri.
4. `apps/polvo-settings/src/main.rs` — `logout` usa
   `polvo_ipc::send_action(Action::Quit)` direto. É um
   comando de CLI dirigido ao Niri; não passa pelo `Shell`.
5. `polvo-session` (logind) e `polvo-system` (D-Bus) NÃO
   dependem do Niri: sessão, bloqueio e serviços já são
   independentes do compositor (Fases 5/6). O `run()` do
   shell (`shell_run.rs`) depende do Niri só via `Shell` +
   protocolo Wayland cliente (`polvo-wayland`).

## Decisão

Trait `WindowManager` em `polvo-ipc` (o crate que já isola
o protocolo do compositor, ver ADR 0003), com exatamente as
operações que o `Shell` usa hoje:

```rust
pub trait WindowManager {
    fn connect_event_stream(&mut self) -> Result<()>;
    fn is_connected(&self) -> bool;
    fn poll_events(&mut self) -> Result<Vec<Event>>;
    fn reconnect(&mut self) -> Result<()>;
    fn send_action(&mut self, action: &Action) -> Result<()>;
    fn backend_name(&self) -> &'static str;
}
```

- `NiriClient` implementa o trait delegando para os métodos
  inerentes que já existiam (Fases 4/8) e para a função
  livre `send_action`. Comportamento idêntico; nenhum teste
  da Fase 4/8 mudou de expectativa.
- `Shell.niri` vira `Box<dyn WindowManager>` (default:
  `NiriClient`), com `Shell::set_window_manager` para
  injetar outro backend (testes, futuro compositor). Os
  5 pontos de ação do `shell.rs` passam a chamar
  `self.niri.send_action(...)` em vez da função livre —
  é a única mudança de comportamento visível: a ação agora
  vai para o backend instalado, não sempre para o Niri.
- `polvo-compositor::LocalWindowManager` implementa o
  trait sobre o modelo de estado puro da Fase 10
  (`WindowManagerState` + `WorkspaceSet`): conecta sempre
  (em memória), sintetiza `Event`s a partir das mutações
  de estado, aplica as 5 ações (foco/fechar/mover/quit —
  `Quit` marca `shutdown_requested`). É a prova de que o
  shell roda contra o compositor próprio sem mudar uma
  linha da lógica do `Shell` — só o ponto de construção.
- `polvo-settings logout` continua no Niri por enquanto
  (é um comando dirigido ao compositor em execução; quando
  o compositor próprio for o padrão, o logout passa a ser
  `polvo-session::terminate` + `Quit` do backend ativo —
  registrado como pendência, não feito aqui para não mudar
  o comportamento da CLI sem sessão para testar).

## O que NÃO foi abstraído (de propósito)

- Os tipos `Window`/`Workspace`/`Event` continuam sendo os
  do `polvo-ipc`: o `LocalWindowManager` os produz a partir
  do modelo próprio (conversão no adaptador), em vez de
  criar tipos paralelos e reescrever `dock`/`overview`/
  `panel`. A troca de tipos é trabalho da fase de migração
  real, quando o shell passar a rodar de fato sobre o
  compositor; aqui, o adaptador prova o caminho sem o custo
  da reescrita.
- `connect_niri()`/`niri_connected()` mantêm o nome com
  "niri" no `Shell` (são métodos públicos usados em testes
  e no `run()`): renomear seria cosmético e quebraria
  chamadores sem ganho. O nome é histórico; o comportamento
  já é genérico (delega ao backend instalado).

## Consequência

- O shell continua funcionando sobre o Niri exatamente como
  antes (testes da Fase 8 passam sem mudança, incluindo o
  teste de reconexão com socket real).
- O compositor próprio ganha um adaptador testado que fala
  a língua do shell — a migração futura é trocar o backend
  no ponto de construção, não reescrever o shell.
- Risco registrado: `Event::Unknown` (variante do protocolo
  Niri) não tem equivalente no modelo próprio; eventos do
  compositor próprio que não mapeiam para o enum viram
  `WindowsChanged`/`WorkspacesChanged` (estado completo),
  nunca `Unknown` com JSON Niri.
