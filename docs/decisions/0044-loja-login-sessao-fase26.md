# ADR 0044 — Loja, login sem autologin e troca de sessão (Fase 26)

Data: 2026-12-14. Autorização: usuário 13:06 -03 ("Pode
começar a Fase 26"), com acréscimos 13:07–13:09 -03
(lentidão ao abrir apps; sem interface para trocar de
sessão; ao sair voltava direto para a mesma sessão; tirar
o login automático e usar usuário/senha próprios definidos
por ele — valor da senha não registrado aqui).

## Contexto

Primeiro teste em hardware real (ISO da Fase 25): loja
vazia mesmo conectado, sistema lento ao abrir apps, sem
caminho visível de sair/trocar sessão e logout relogando
na hora. Diagnóstico completo em
`docs/evidence/fase26/DIAGNOSIS.md`.

## Decisões

1. **Loja: `ca-certificates` explícito na lista de
   pacotes.** Causa raiz provada e reproduzida: sem trust
   store (`/etc/ssl` inexistente), o download do catálogo
   do Flathub falhava no TLS (curl 77). O pacote é só
   Recommends do flatpak/libcurl e o build usa
   `--apt-recommends false`. Regra que fica: Recommends
   essencial tem que estar listado explicitamente, como já
   valia para o plugin Flatpak da loja. Sem catálogo
   AppStream embutido na ISO (pesado e envelhece; a loja
   baixa na primeira abertura com rede), sem PackageKit
   (apps .deb na loja é decisão de produto separada) e sem
   agente Polkit gráfico (as regras do Flatpak + live-config
   dão YES ao usuário live em sudo).
2. **Sem autologin; greeter no boot e ao sair.** O
   bootappend-live passa `username=polvolunarck
   user-fullname=polvolunarck noautologin` (normal e
   failsafe) para o live-config não injetar
   `autologin-user`; o drop-in do LightDM perde
   `autologin-session`, fixa
   `greeter-session=lightdm-gtk-greeter`,
   `user-session=polvo` (Polvo Desktop continua o padrão
   selecionado; GNOME/Niri/compositor próprio são opções
   no seletor) e `allow-guest=false`. Isso substitui a
   decisão anterior de autologin no boot.
3. **Usuário live criado no hook de build.** O live-config
   não tem parâmetro de boot para senha customizada, então
   `config/hooks/live/0100-polvo-fase26.hook.chroot` cria
   o usuário (UID 1000, home do skel, grupos do live +
   sudo) com a senha definida pelo usuário — só o hash
   SHA-512 vai no repo/ISO, que são públicos; o usuário
   foi avisado. AccountsService fixa `Session=polvo`.
4. **Caminho visível de sair sem mudar Rust:** botão
   "Sair" na Waybar do skel (sessão Niri), entrada
   "Sair / trocar sessão" no menu de apps
   (`polvo-logout.desktop` + script que encerra a sessão
   logind e volta ao greeter) e o Config → Sair que o
   shell já tinha.
5. **Desempenho ao abrir apps, só configuração:** hook
   mascara globalmente os serviços de usuário
   `waybar`/`mako`/`localsearch-3` (duplicavam os spawns
   das sessões; spawns manuais continuam) e gera caches
   de fontes/ícones que faltavam; drop-ins
   `ConditionKernelCommandLine=!boot=live` tiram
   apt-daily/apt-daily-upgrade/NetworkManager-wait-online
   do caminho no live USB, sem mudar o sistema instalado.
   Sem preload/earlyoom: sem evidência e daemon a mais
   numa distro leve. Zram já existia e estava certo.

## Limites

Loja listando/instalando, greeter/login/troca de sessão e
desempenho real só o reteste do usuário no hardware fecha;
imagem/VM provam a configuração, não a experiência.
Persistência antiga pode esconder usuário/home novos.
