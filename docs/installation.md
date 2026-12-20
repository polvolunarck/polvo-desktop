# Instalação — Polvo Desktop 0.1

## Requisitos

- **Debian 13 (Trixie), amd64.** O pacote é `Architecture: amd64`
  e as dependências foram verificadas no índice do trixie.
- **Niri como compositor** — para a sessão iniciar. O Niri NÃO
  está no Debian 13: vem do repositório Dux Labs (o mesmo do
  Polvo OS 0.1). No Polvo OS ele já está instalado; num Debian
  puro, adicione o repositório Dux Labs e instale o `niri` antes
  (o pacote só o marca como `Recommends` — ver ADR 0016).
- **Gerenciador de login** que leia `/usr/share/wayland-sessions`
  (LightDM, GDM, ...). No Polvo OS: LightDM, já instalado.
- O resto (`libwayland-client0`, `libpipewire-0.3-0t64`,
  `libxkbcommon0`, `fonts-cantarell`, `libc6`, `libgcc-s1`) vem
  do trixie pelo apt, como dependências do pacote.

## Instalar o .deb

```sh
sudo apt install ./polvo-desktop_0.1.0-1_amd64.deb
```

O `apt` resolve as dependências do trixie. Se o Niri não
estiver instalado, o apt avisa que o `Recommends: niri` não foi
satisfeito — instale-o do Dux Labs (no Polvo OS, já está lá).
Instalação sem o Niri funciona (os binários instalam), mas a
sessão "Polvo Desktop" não inicia sem compositor.

O que o pacote instala:

| Arquivo | Papel |
|---|---|
| `/usr/bin/polvo-shell` | painel, dock, overview, grade, quick settings |
| `/usr/bin/polvo-settings` | configurações (CLI) |
| `/usr/bin/polvo-runner` | lançador de apps (CLI) |
| `/usr/bin/polvo-desktop-session` | lançador da sessão (Niri + config do Polvo) |
| `/usr/share/polvo-desktop/niri-polvo.kdl` | config do Niri da sessão |
| `/usr/share/polvo-desktop/config.toml.example` | exemplo de config do usuário |
| `/usr/share/wayland-sessions/polvo.desktop` | entrada "Polvo Desktop" no login |

Nada é instalado como serviço systemd e não há `postinst`:
a instalação e a remoção são só arquivos (ver ADR 0016).

## Selecionar "Polvo Desktop" na tela de login

1. Na tela do LightDM (ou outro greeter), escolha o usuário.
2. No seletor de sessão (ícone ao lado do nome, ou menu
   "Sessão"), escolha **Polvo Desktop**.
3. Entre com a senha. O Niri sobe com a config do Polvo e lança
   o `polvo-shell` (painel superior, dock inferior).

## Voltar ao desktop anterior

Na tela de login, escolha a outra sessão (**Niri** ou a que
usava antes) no mesmo seletor. O Polvo Desktop não remove nem
altera nenhum desktop existente: as duas sessões coexistem e a
escolha é por login. Para sair da sessão Polvo sem trocar de
usuário: Mod+Shift+E (sair do Niri) e escolha a outra sessão.

## Desinstalar

```sh
sudo apt remove polvo-desktop
```

Remove os binários, o lançador, a config do Niri e a entrada de
sessão. **Preservado:** `~/.config/polvo/config.toml` (a config
do usuário — o pacote nunca a toca, nem instala nem remove).
Se quiser apagar a config também, remova o arquivo à mão.

## Configuração

Copie o exemplo e ajuste:

```sh
mkdir -p ~/.config/polvo
cp /usr/share/polvo-desktop/config.toml.example ~/.config/polvo/config.toml
```

Ou use o `polvo-settings` (`polvo-settings set theme light`,
`polvo-settings favorites add foot`, ...). O shell recarrega
tema e segundos ao vivo (a cada 5 s); altura do painel e tamanho
do dock só valem no próximo início da sessão. TOML inválido: o
shell avisa no log e usa os padrões.

## Limitações conhecidas (0.1)

- **Notificações:** o `mako` (Polvo OS) detém
  `org.freedesktop.Notifications` na sessão; o servidor próprio
  do polvo-shell só assume o nome se o mako não estiver rodando
  (ADR 0011). Trocar o mako pela central própria é decisão de
  empacotamento do Polvo OS — por enquanto, as notificações dos
  apps vão para o mako e a central do shell fica vazia.
- **Área de transferência e arrastar-e-soltar:** não
  implementados (Fase 7) — precisam de `wl_data_device` antes
  de qualquer teste.
- **Prova de login gráfico só no alvo:** a sessão foi testada
  aqui de forma isolada (lançador contra um `niri` falso, `.deb`
  extraído, binários sem sessão) — o login real com LightDM +
  Niri + polvo-shell visível só acontece na ISO do Polvo OS /
  hardware real. Ver `docs/STATUS.md` (Fase 9).
- **Sem ícone de sessão:** o `polvo.desktop` não referencia
  ícone (não há arte do Polvo Desktop nesta fase); o greeter
  mostra o nome sem ícone.
- **Mod+A / Mod+O:** Mod+A abre a grade do Polvo OS
  (`polvo-grid`); Mod+O abre a visão geral do Niri. A grade e
  a overview próprias do shell abrem pelo botão lançador do dock
  e pelo "Atividades" do painel (o shell ainda não tem gatilho
  por atalho — ver ADR 0016).
