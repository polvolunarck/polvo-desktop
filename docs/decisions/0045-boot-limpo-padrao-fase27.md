# ADR 0045 — Boot limpo como padrão; persistência explícita

Data: 2026-12-14. Fase 27.

## Contexto

A ISO da Fase 26 deu kernel panic no primeiro reteste em hardware real
(“Attempted to kill init! exitcode=0x00007f00”), depois de a Fase 25 ter ligado
no mesmo PC. A investigação da Fase 27 não reproduziu o panic:

- ISO limpa bootou pelo kernel/initrd e entrou no systemd;
- ISO com persistência antiga simulada montou o overlay, terminou o
  live-config, iniciou o LightDM e alcançou `graphical.target`;
- kernel da Fase 26 é byte a byte igual ao da Fase 25;
- conteúdo do initrd é igual ao da Fase 25, ignorando mtimes;
- os únicos pacotes novos foram `ca-certificates` e `openssl`.

Logo, não há evidência de regressão da imagem. Gravação do pendrive,
persistência real corrompida/incompatível ou condição de firmware/hardware
continuam possíveis e só o reteste limpo no hardware fecha.

Mesmo assim, a entrada padrão antiga tinha `persistence`: um overlay criado
para outra ISO podia sequestrar silenciosamente o boot de uma ISO nova. Isso
é um risco de produto, independente de ter sido a causa deste panic.

## Decisão

1. `--bootappend-live` não contém mais `persistence`.
2. O menu GRUB passa a ser próprio, em
   `config/bootloaders/grub-pc/grub.cfg`, com:
   - “Polvo OS - iniciar limpo (recomendado)” como padrão, sem persistência;
   - “Polvo OS - iniciar com persistencia” como segunda entrada, acrescentando
     `persistence`;
   - “Polvo OS - modo seguro (fail-safe)”, sem persistência;
   - instalador e opções avançadas preservados;
   - “Verificar integridade do pendrive” em Utilitários, sem persistência.
3. As entregas da Fase 26 permanecem intactas: loja com `ca-certificates`,
   greeter sem autologin, usuário `polvolunarck`, Sair visível e seletor de
   sessão limpo.

## Consequências

- Quem usa persistência escolhe a segunda entrada no menu. O dado antigo não
  é apagado nem renomeado; ele só deixa de ser montado por padrão.
- O primeiro boot de uma ISO nova é reproduzível e não depende do estado
  anterior do pendrive.
- Se o boot limpo falhar, a entrada de verificação de integridade separa
  mídia corrompida de problema de overlay/sessão.
- A causa exata do panic no hardware continua não declarada até o reteste.

## Adendo — Xorg do greeter

A prova de boot da Fase 27 achou um segundo defeito real: sem autologin, o
greeter GTK do LightDM precisa de Xorg, e a imagem não tinha
`xserver-xorg-core` (só `xserver-common` e XWayland). O `lightdm.service`
falhava e o boot caía no tty1. O autologin antigo escondia isso. Decisão:
incluir `xserver-xorg-core`, `xserver-xorg-input-libinput` e
`xserver-xorg-video-fbdev` explicitamente na lista de pacotes, mantendo o
build sem recommends. É o mínimo para o greeter; as sessões continuam Wayland.
