# ADR 0034 — Flush e foco X11 no Ciclo 4: o que foi provado e o que quebrou

- **Status:** Aceito (Fase 17, 2026-12-10)
- **Contexto:** Ciclo 4 (VM QEMU 8.2.2, ISO #82, virtio-gpu, FAT POLVO17),
  `.deb` Fase 17 (7.967.030 bytes, SHA256
  `bb16799158a9aaf829f92acc9b8ed3c7ce3bc93c5c96dae8bb1ea75773f98e04`).
  Diagnóstico detalhado em `docs/evidence/fase17/c4/DIAGNOSIS.md`.

## Decisões

### 1. Flush do servidor — PROVADO no alvo

`flush_clients()` após eventos do libinput e no timer de 16 ms (ADRs
0032 implementada). A tecla imediata no foot1 (`key-test.txt` =
`key-ok`, só o foot1 conectado) é a prova que faltava no Ciclo 3:
o primeiro comando funcionou, sem depender de outro cliente.

### 2. Foco de teclado X11 — PROVADO no mapeamento, parcial na digitação

`register_x11_surface()` (ADR 0033 implementada): quando o Firefox
mapeou, o modelo focou nele (`nenhum -> firefox-esr`) e o seat seguiu.
Ctrl+L abriu o dropdown da barra de endereço e as teclas de `polvo`
foram entregues com `foco=true`. **Mas o texto não apareceu na barra
de endereço** (screendumps `c4-09.png` e `c4-09-crop.png`).

Hipóteses, sem prova neste ciclo (não foi possível distinguir):

- (a) O dropdown é uma popup X11 separada: o XWayland pode ter movido
  o foco X para ela, enquanto o compositor continua focando a
  `wl_surface` principal — as teclas chegam à superfície certa no
  Wayland e se perdem no X.
- (b) A janela principal não apresentou o novo buffer com o texto
  (dano/apresentação).

Decisão: na Fase 18, logar o foco X do XWM ao abrir o popup e testar
digitar num campo de texto de página (sem popup) em vez da barra de
endereço. Não declarar "tecla no Firefox" como provada até o texto
ficar visível.

### 3. Clipboard — PROVADO, com a correção do valor esperado

`clip-test.txt` = `ola\n`. O plano do ciclo esperava `hi` para o
payload `b2xh` — **errado**: `base64 -d <<< b2xh` = `ola` (`hi` seria
`aGk=`). O clipboard entregou exatamente o conteúdo codificado; a
oferta (5 mimes), o `receive` do foot2 e o `send` do foot1 estão nos
logs. O `clip-test TIMEOUT` do autotest foi uma corrida de tempo (o
arquivo foi criado logo depois da janela de 180 s, sob TCG lento).
Decisão: o harness do Ciclo 5 usa `aGk=` se quiser "hi" (ou aceita
`ola`), e espera mais tempo antes de declarar timeout — sempre
conferir o arquivo no FAT antes de aceitar o veredicto do autotest.

### 4. Novo bug: o foco cai numa subsuperfície

Após o Firefox fechar, o foco do teclado foi para `wl_surface@17`,
uma subsuperfície do foot1 (706×5), e não para uma toplevel. As teclas
seguintes (`sh /tmp/f17.sh stop`, Ctrl+C, `echo FOOT2ALIVE > …`)
foram entregues com `foco=true` a essa subsuperfície e se perderam:
nada executou, o `stop` não rodou (foi preciso `system_powerdown` via
HMP), `foot2alive.txt` nunca foi criado, e o foot2 não despachou
nenhuma tecla depois do Enter do paste.

Causa provável: a resolução de foco (fallback após fechar janela)
devolve a última superfície que fez commit — subsuperfícies comitam o
tempo todo — em vez da toplevel da janela focada.

Decisão (Fase 18): `focused_window_surface()` só deve devolver
superfícies toplevel ou popup, nunca subsuperfície; o fallback de foco
ao fechar uma janela deve mirar a toplevel da janela anterior. Teste:
fechar uma janela X11 e digitar na janela Wayland restante.

### 5. Click-to-focus não exercitado na VM

Zero eventos de ponteiro em todo o `f17-comp.log` (270 linhas
`libinput:`, todas teclado). O mouse emulado do QEMU não chega ao
libinput do seat neste guest — o código de click-to-focus da Fase 17
só está provado por teste de unidade no host. Decisão: no Ciclo 5,
verificar o ponteiro antes (`libinput debug-events` no guest); se o
mouse emulado não aparece, documentar como limite do harness e testar
o clique no hardware real.

### 6. Login gráfico — PROVADO

LightDM com autologin polvo-compositor, foot dentro da sessão,
FrameStats apresentados=2/vblanks=2/falhas=0, screendump `login-01.png`.
Fecha o item parcial da Fase 14. O que continua sem prova: digitar no
foot do login (o foco pode cair na mesma subsuperfície — item 4) e
sessão longa.

### 7. polvo-shell sob o Niri — causa raiz fora do código

A config embutida na ISO #82 tem comentários `#` (linhas 98–101) em
vez de `//`: o Niri falha ao parsear o KDL no boot e nenhum
`spawn-at-startup` roda (conferido extraindo o `filesystem.squashfs`
da ISO — o diff contra a fonte do host é exatamente essas 4 linhas).
É o bug da Fase 14, corrigido na fonte depois da build #82; a correção
já está no `.deb` da Fase 17 e só chega ao sistema na próxima build
da ISO (v0.2-candidate). Além disso o Niri não tem saídas nesta VM
(renderer de software ignorado, sem alocador) — limite do ambiente.

## Consequências

- FrameStats da sessão local: apresentados=341, vblanks=341,
  falhas=0.
- O que a VM não prova (GPU Ironlake real, desempenho real, sessão
  longa real) continua pendente para o hardware real do usuário.
- Fase 18 (proposta): fix do foco da subsuperfície; investigação do
  foco X na popup do Firefox; verificação do ponteiro no guest;
  levar o `.deb` com o KDL corrigido para a próxima ISO.
