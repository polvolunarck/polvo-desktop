# ADR 0047 — Atualizador do sistema instalado: repo apt próprio, metapacote como trava kernel×driver, GNOME Software + PackageKit primeiro

Data: 2026-12-17. Fase 35 (preparação — só desenho, nada implementado).
Desenho completo: `docs/evidence/fase35/atualizador/DESENHO.md`.

## Contexto

O usuário quer, com o Polvo OS instalado no HD, um botão Atualizar no
GNOME atualizando pacotes inclusive o kernel — sem regravar pendrive
nem reinstalar a cada fase. Trava obrigatória: kernel novo só entra
quando existir o driver Wi-Fi AIC8800DC compilado para ele (módulo
preso à versão do kernel, sem DKMS na imagem por leveza).

Estado atual relevante: fases oficiais com ISO no GitHub; kernel
pinado e **sem** o metapacote `linux-image-amd64` instalado; driver e
configuração entram na ISO como arquivos soltos (hooks/includes), não
como pacotes; `polvo-desktop` é .deb mas com versão congelada em
0.1.0-1; GNOME Software só com plugin Flatpak, sem PackageKit.

## Decisão (proposta, aguardando aprovação do usuário)

1. **Repo apt nosso no GitHub Pages**, em repositório separado
   (`polvo-OS-apt`), deploy por GitHub Actions sem commitar .deb em
   branch. Suite própria `polvo`, estrutura `dists/` + `pool/`,
   índices gerados com `apt-ftparchive`, `InRelease` assinado com
   chave GPG dedicada (privada como secret desse repo; backup offline
   com o usuário; pública dentro da ISO e do pacote
   `polvo-os-keyring`, fonte deb822 com `Signed-By`). Pool guarda a
   fase atual + anterior; os .deb também vão como assets da release
   oficial da fase. Pacotes nossos: `polvo-os` (metapacote/marcador),
   `polvo-os-keyring`, `polvo-os-config` (config que hoje é
   includes/hooks, migrando incrementalmente), `polvo-desktop`
   versionado por fase e `polvo-aic8800dc-<kernel>`. Pacotes do
   Debian (kernel incluso) continuam vindo dos espelhos do Debian.
2. **Trava pelo metapacote**: `polvo-os` da fase depende do
   `linux-image-<versão>` exato **e** do
   `polvo-aic8800dc-<mesma versão>`; os dois só são publicados
   juntos, depois que o driver compila. Sem driver, o metapacote novo
   não é publicado e nenhum kernel novo é oferecido (sem
   `linux-image-amd64`, o apt não puxa kernel sozinho). Pin −1 só no
   metapacote genérico do Debian como cinto extra; `Conflicts`
   avaliado na implementação. Kernel antigo fica no GRUB como volta
   atrás. Hold/pin como trava principal, DKMS e republicar kernel
   foram descartados (frágil, pesado, virar mantenedor de kernel).
3. **Botão via GNOME Software + PackageKit primeiro** (offline
   update: baixa, reinicia, aplica no boot), com lançador "Atualizar
   o sistema" e AppStream do metapacote mostrando "Fase N
   disponível". App próprio leve (`polvo-atualizar`) fica desenhado
   como plano B, com critério de abandono explícito: se a prova em VM
   do aptcc com kernel de nome novo/conffile/falha no meio falhar,
   volta-se ao usuário antes de insistir.
4. **Falha**: download completo antes de aplicar, pré-checagens de
   espaço (incl. `/boot`)/energia/estado do dpkg, `force-confold`,
   botão Reparar (`dpkg --configure -a` + `apt-get -f install`),
   kernel antigo no GRUB e pool com a fase anterior como rollback
   possível. Snapshot completo fora do desenho base.
5. **Fase atual = versão do `polvo-os` instalado**, espelhada em
   `/etc/os-release` (`PRETTY_NAME="Polvo OS — Fase N"`, via
   `dpkg-divert` no `polvo-os-config`) e `/etc/polvo-fase`. Live USB
   (com ou sem persistência) não atualiza sistema: detecta, explica e
   aponta para instalação no HD ou ISO nova; Flatpak continua
   atualizando. Instalação antiga no HD faz bootstrap único com
   `polvo-os-keyring` + `polvo-os` da release.
6. **Ordem em fases pequenas com prova em VM**: 35b repo assinado sem
   mudar o sistema → 35c pacotes reais + ISO montada deles +
   instalação em disco virtual → 35d botão + trava provada (inclusive
   prova negativa: sem driver, kernel não aparece) → 35e falha/reparo
   provados. Nada compila/publica sem ordem do usuário; releases
   anteriores protegidas.

## Consequências

- Quem instala no HD passa a receber fase nova como atualização, sem
  regravar pendrive; a ISO continua para instalação nova/resgate/live.
- Correção de segurança de kernel chega com o atraso de uma
  publicação nossa (respin `polvo-os` X.1 sem ISO nova) — preço
  consciente da trava, a confirmar com o usuário.
- A chave de assinatura do repo vira ativo crítico: vazamento ou
  perda afeta todo sistema instalado; daí repo separado mínimo e
  backup offline.
- Configuração do sistema ganha dono no dpkg (`polvo-os-config`):
  atualizar teclado/GNOME/Wi-Fi vira atualização de pacote, mas cada
  arquivo migrado precisa de cuidado com conffile/edição do usuário.
- Secure Boot ligado continua incompatível com o módulo não assinado;
  documentar como requisito ou investir em MOK é decisão do usuário.

## Não provado / pendente

Tudo: é desenho. PackageKit no trixie (plugin dentro ou fora do
pacote `gnome-software`, peso exato), aptcc com kernel de nome novo,
offline update com conffile editado, comportamento do
debian-installer quanto a fontes apt numa instalação real, e Wi-Fi
real após troca de kernel (só no hardware dele) são itens de prova
das fases 35b–35e. Decisões do usuário listadas no fim do DESENHO.md
(ordem instalação×atualizador, hospedagem, backup da chave, respin
X.1, automático vs. botão, Rota A vs. B, bloqueio no live, Secure
Boot, snapshot).
