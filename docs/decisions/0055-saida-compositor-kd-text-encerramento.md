# ADR 0055 — Saída do compositor sem tela preta (KD_TEXT + encerramento explícito)

Data: 2026-12-21. Relato do usuário (13:42 -03, ISO Fase 38,
hardware Intel Ironlake i915, greeter LightDM Xorg, GNOME
padrão): sair do compositor próprio deixa tela preta. Na VM
(QEMU virtio-gpu) sair pelas Configurações rápidas voltava
ao greeter (`docs/evidence/fase38/vm-final/17-greeter-apos-polvo.png`)
— a VM escondia o defeito.

## Causa mais provável (confirmada no código, não no hardware)

`vt.rs`: `VtHandle::acquire` guardava `previous_mode` e o
`Drop` só restaurava se ele NÃO era `Graphics`. O greeter
Xorg do LightDM já deixa o VT em `KD_GRAPHICS`; logo, ao
sair, nada restaurava `KD_TEXT` — o VT ficava em modo
gráfico com o último quadro/preto e o greeter podia não
retomar no i915 real. É o comportamento oposto ao do
wlroots/sway, que restauram `KD_TEXT` ao destruir a sessão.
Achado da prova na VM (2026-12-21): na sessão do LightDM
o compositor nem assumia o VT — sem tty de controle e
`/dev/tty8` é `root:tty 0600` sem ACL para o usuário
(EACCES; log: "VT assumido: não"). Quem punha o VT em
gráfico era o logind/LightDM, e a restauração nunca
rodava na sessão real. Tentativa de abrir o VT pela sessão
libseat/logind (`TakeDevice` de `/dev/tty{VTNR}`, como o
DRM) também falha: o logind recusa tty (EAGAIN, provado na
VM). Correção: regra udev no pacote
(`70-polvo-vt.rules`: `tty[0-9]*` grupo `video` 0660 — o
usuário da sessão já está em `video` para o DRM) destrava
a abertura direta; a tentativa via sessão fica como
fallback para seatd. E `KDSETMODE` exige
`CAP_SYS_TTY_CONFIG` (EPERM mesmo com o fd aberto —
provado na VM): o `postinst` faz
`setcap cap_sys_tty_config+ep` no binário do compositor
(best-effort). Com regra udev + capability, a VM provou
`VT assumido (VT 8)`, modo anterior Graphics e
`encerramento: KD_TEXT restaurado`, greeter visível.
Contribuíam: encerramento implícito por ordem de campos no
`Drop` (sem sequência nem log), nunca trocar de volta ao VT
anterior quando fomos nós que ativamos o nosso, e o
lançador com `exec` (sem rede de segurança se o compositor
morresse). Filhos do autostart já eram mortos com
kill+wait; apps do usuário/XWayland rootless não detêm DRM
master (clientes Wayland), mas também não eram encerrados
explicitamente. `PauseSession` só suspende quadros — quem
revoga dispositivos é o libseat/logind (mantido).

## Decisão

Sequência de encerramento explícita e logada
(`LocalSession::shutdown`, chamada pelo binário quando o
loop para — qualquer caminho: Sair nas QS via IPC `Quit`,
Super+Q, Ctrl+Alt+Backspace, SIGINT/SIGTERM — e pelo `Drop`
como rede de segurança, idempotente):

1. filhos do autostart mortos e recolhidos;
2. loop solto (display/clientes, fonte do XWayland — o
   processo morre com ela —, libinput, notifier libseat);
3. gráficos soltos (`X11Wm`, `DrmCompositor`/DRM master,
   EGL) em `ServerState::shutdown_graphics`;
4. VT restaurado (`VtHandle::release`): `KD_TEXT` **sempre**
   que assumimos o VT, mesmo se o modo anterior era gráfico
   (quem entra depois põe o modo dele), e volta ao VT
   anterior só se fomos nós que ativamos o nosso
   (`VT_ACTIVATE` sem espera, para não bloquear o logout se
   o dono do VT destino não confirmar). A decisão pura é
   `vt::restore_plan`, com testes. Falha a meio da assunção
   também desfaz (KD_TEXT + volta de VT).

Lançador `polvo-compositor-session` sem `exec`: espera o
compositor, tenta repor `KD_TEXT` (best-effort via python3;
na sessão do LightDM também não tem permissão no tty —
registado no log, nunca bloqueia) e sai com o código dele.
Sinais são repassados ao filho.

Achado lateral: as Configurações rápidas do visual 2 não
tinham botão de Sair (só Desligar via logind; `QuickAction::Logout`
existia sem hit-test). Ganharam o 5.º botão circular
(captura, configurações, bloquear, **sair**, desligar) com
glifo próprio; o Sair pede `Quit` ao gestor (IPC do
compositor próprio ou Niri).

## Prova

Host: testes da lógica pura (`restore_plan` sempre KD_TEXT,
volta de VT só se trocamos), encerramento idempotente e
hit-test do botão Sair; suíte completa, clippy e fmt nas
duas toolchains (stable e Rust 1.85.1) — números no
`docs/STATUS.md` e em `docs/evidence/saida-compositor/`.
VM (ISO Fase 38 + `.deb` novo por FAT): entrar no
compositor e sair por cada caminho (QS Sair, Super+Q,
Ctrl+Alt+Backspace), greeter visível após cada saída e
entrar de novo — capturas e logs em
`docs/evidence/saida-compositor/`.

## Não provado

Hardware real/Ironlake: a causa é a mais provável pelo
código e a correção é a padrão (wlroots), mas só o reteste
do usuário na ISO com a correção prova o greeter voltando
no PC dele. Sem ISO nova nesta etapa (regra: só compila
quando ele mandar) — código no repo público e `.deb` pronto
em `packaging/build/`.
