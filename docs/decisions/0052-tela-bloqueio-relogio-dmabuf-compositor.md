# ADR 0052 — Tela de bloqueio real com relógio + dmabuf

Data: 2026-12-20. Estado: aceita e implementada (prova por
testes automatizados com cliente Wayland in-process e
autenticador falso; VM, hardware real e PAM real pendentes
— ver "Não provado").

## Contexto

O usuário aprovou a última etapa da lista do compositor:
tela de bloqueio real com o relógio que ele pediu na Fase
35 (fundo preto sólido, `HH:MM:SS` gigante no centro,
fonte condensada pesada, horas/minutos em branco quente,
segundos no mesmo tamanho em cinza bem escuro, dois-pontos
como pares de quadradinhos vermelho-coral, sem data nem
rótulos — desenho e mock em
`docs/evidence/fase35/bloqueio/`), e depois dmabuf.

O desenho da Fase 35 registrou dois fatos: o Smithay 0.7
tem o módulo servidor de session-lock mas o compositor não
o tinha ligado, e o overlay `LockScreen` do polvo-shell
não era trava (só sinalização ao logind, sem senha). Esta
etapa resolve os dois no compositor próprio e liga o
`linux-dmabuf`.

## Decisões

### 1. Duas travas, um estado só (`lock.rs`)

- **Interna** (a do usuário): o compositor desenha o
  relógio e pede a senha. É a única forma de entregar o
  visual aprovado nesta sessão.
- **Protocolo** (`ext-session-lock-v1`, suportado pelo
  Smithay 0.7.0 pinado): cliente de trava externo (ex.:
  gtklock) pode travar; as superfícies dele são as únicas
  desenhadas e as únicas com entrada. Cliente que morre
  travado mantém a sessão travada (comportamento do
  protocolo — seguro).

Nunca as duas ao mesmo tempo: pedido de protocolo com a
interna ativa é recusado (`finished`), e a interna não
trava por cima da de protocolo. O `unlock` do protocolo
só destrava se a trava corrente é a dele — um
`unlock_and_destroy` inválido nunca derruba a interna.

Enquanto travado: plano de render vazio (janela nenhuma
desenha, nem shell, nem cursor, nem fantasma de animação,
nenhum frame callback para cliente escondido), foco de
teclado fora das janelas, ponteiro sem alcançar cliente
(na de protocolo, só a superfície de trava), grabs
cancelados e atalho nenhum do compositor funciona — nem
o de sair. O modelo de janelas continua vivo atrás;
desbloquear devolve foco e plano como estavam.

### 2. Autenticação PAM por FFI direto (`pam.rs`)

Sem crate nova: as crates de PAM são pouco mantidas e
embrulhariam as mesmas seis funções. FFI direto contra
`libpam.so.0`, linkado pelo soname (`build.rs`,
`-l:libpam.so.0`) — o build não exige `libpam0g-dev` e a
libpam existe em todo Debian. Serviço `polvo-compositor`
(arquivo em `packaging/pam.d/`, `common-auth` +
`common-account`); sem o arquivo no sistema, cai para o
serviço `login`, nunca para o `other` (que nega tudo e
trancaria o usuário fora).

Segurança: a senha vive numa `SecretString` que zeroiza
ao limpar/cair, a autenticação roda em thread (o PAM pode
demorar — atraso anti-força-bruta, módulos de rede) e o
loop nunca espera. O resultado é só sucesso/falha: a tela
mostra erro genérico (campo e pontinhos coral), sem
motivo, e nada de senha/hash/motivo vai para log. Mensagens
do PAM são descartadas em silêncio. O autenticador é
abstraído (`Authenticator`); os testes injetam um falso —
teste nunca fala com o PAM real.

Entrada da senha pelo keymap do seat (ABNT2, `ç` direto),
com composição de teclas mortas (´+a=á etc.), repetição de
tecla segurada, Backspace/Esc/Ctrl+U e Caps Lock acendendo
o contorno do campo. Campo discreto em pílula (mock 2 da
Fase 35) só aparece ao digitar; parado, só o relógio.

### 3. Visual e fonte

Proporções e cores do mock: relógio a ~80% da largura,
`#f7f3ec` / `#2e2e2e` / `#ff5a4e`, quadradinhos de
0,085em, campo 420×54 a 62% da altura com o relógio a
36% quando digitando (50% parado).

A fonte do mock é a Noto Sans Condensed Black. Em vez da
Oswald proposta no desenho (sem pacote no Debian, exigiria
baixar o arquivo), o repo embarca um **subset só-dígitos**
dela: 3,2 KB, família renomeada "Polvo Clock" (a OFL 1.1
não deixa versão modificada usar o nome original),
licença junto e script reprodutível
(`make-clock-font.py`). A forma versionada é texto
(`assets/fonts/PolvoClock.ttf.b64` — o push de snapshot
do GitHub só aceita UTF-8) e o `build.rs` decodifica e
embute a fonte no binário: sem busca de caminho em
runtime. Fidelidade ao mock é total nos dígitos — é a
mesma fonte. Se o carregamento falhar, cai para a sans
negrito do sistema e registra.

Render: um `MemoryRenderBuffer` por saída, repintado só
quando algo muda (segundo, pontinhos, erro) — parado,
1×/s com dano só no retângulo do relógio; sem mudança,
nenhum quadro é apresentado e nenhuma alocação nova por
quadro. Supersample inteiro (1–2×) para escala fracionária.

### 4. Como trava

- Atalho configurável `shortcuts.lock` (padrão `Super+L`).
- Inatividade configurável `[lock] idle_timeout_seconds`
  (padrão 300 = 5 min; 0 desliga). Toda tecla/ponteiro
  zera o contador.
- Botão Bloquear do shell (ver §5).
- Sinal `Lock` do logind (thread escutadora; só na sessão
  real) e `SetLockedHint` ao travar/destravar. O sinal
  `Unlock` **não** é honrado: desbloquear exige a senha na
  tela, nunca um sinal.

### 5. O overlay falso do shell saiu

`OverlayKind::LockScreen`, a cena e o
`unlock_session()` foram removidos. O botão Bloquear vira
pedido de trava real: o compositor embutido consome no
tick e trava com o relógio; o shell standalone sobre o
Niri lança `swaylock -c 000000` (ext-session-lock + PAM;
`Suggests: swaylock` no pacote) e, sem ele, mostra o erro
nas configurações rápidas. Nenhum caminho finge bloquear.

### 6. dmabuf (`dmabuf.rs`)

O Smithay 0.7.0 suporta o protocolo inteiro (feedback v4);
faltava ligar. O global `zwp_linux_dmabuf_v1` só é criado
quando o backend gráfico sobe, com os formatos do
`GlesRenderer` e o dev_t do nó DRM — sem GPU, não anuncia
e o cliente usa `wl_shm`, como antes. Cada dmabuf criado
é importado de verdade no renderer; falha vira erro do
protocolo para o cliente (cai para shm), nunca janela
preta silenciosa. O resto já existia: o hook pós-commit
importa o buffer da superfície e o tamanho dmabuf já era
lido do `RendererSurfaceState`.

Limite: feedback é o padrão (tranche de render no device
principal). Tranche de scanout por saída (formatos dos
planos DRM, direct scanout) fica para depois da prova em
hardware.

## Provado

Testes in-process (cliente Wayland real contra o
servidor, autenticador falso): travar esconde as janelas
(plano vazio, sem foco, sem superfície sob o ponteiro),
tecla/clique não chegam ao cliente, atalho de sair não
funciona travado, senha errada mantém travado com entrada
zerada, senha certa destrava e devolve plano/foco,
`Super+L` trava, inatividade trava (e 0 nunca), protocolo
trava com `locked` + configure no tamanho da saída +
superfície com foco e destrava pelo cliente, protocolo
recusado com a interna ativa, dmabuf ausente sem GPU e
global da trava presente. Pintura do relógio conferida
por pixel (cores do mock) e visualmente contra o mock.
461 → 476 testes, nas duas toolchains (stable e Rust
1.85.1), clippy `--all-targets -D warnings` e
`fmt --check` limpos nas duas.

## Não provado

- PAM real (nenhum teste autentica de verdade; serviço,
  atraso e conta expirada só no alvo).
- Quadro real da trava na VM/hardware (relógio no tamanho
  certo na tela dele, ç/acentos na senha em ABNT2 real,
  acordar, segundo monitor preto).
- Cliente de trava real (gtklock) contra o protocolo.
- dmabuf com cliente real (Firefox/Chromium acelerado) e
  importação no Ironlake/llvmpipe; direct scanout não
  existe ainda.
- Sinal `Lock` do logind e `LockedHint` contra o logind
  real; swaylock na sessão Niri.
- Suspender e voltar travado.
