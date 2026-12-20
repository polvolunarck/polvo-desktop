# Matriz de compatibilidade

Estado: **Fase 7 concluída com limite honesto (2026-12-08)**.
Atualizado com o que foi verificado de fato neste host (Ubuntu
24.04, sem GPU/sessão Wayland/Niri/serviços) e com as correções
da Fase 7 (ver `docs/decisions/0014-*`). Nada aqui afirma teste
que não aconteceu: "não testado" significa exatamente isso.

Legenda: **provado** = verificado neste host (teste ou execução
real); **parcial** = lógica + testes sem sessão/serviço, sem
prova no alvo; **não testado** = só no alvo; **não
implementado** = não existe código para isso.

| Área | Alvo | Estado | Evidência / limite |
|---|---|---|---|
| Apps Wayland nativos | catálogo `.desktop` + lançamento | **provado (parcial)** | `polvo-runner --list` lista o único app visível do host (LibreOffice); lançamento real: `soffice.bin` vivo ≥ 10 s, RSS ~94 MB, sem display (sem janela verificável — não há sessão). Busca por nome funciona (`polvo-runner libre` → exit 0). |
| Apps .desktop | leitura + lançamento | **provado** | 6 arquivos em `/usr/share/applications`: só `libreoffice-startcenter` visível; `vim` escondido por `TryExec` sem binário (correto pela spec), `qemu`/`python3.12`/`openjdk-21-java`/`libreoffice-xsltfilter` escondidos por `NoDisplay` (correto). `--id` inexistente sai 1. |
| Ícones PNG | hicolor + pixmaps | **provado** | Decodificação real do `libreoffice-startcenter.png` (testes `decode_png_of_real_icon`, `resolves_real_libreoffice_icon`). |
| Ícones SVG | hicolor escalável | **provado** | Decodificação real de SVGs do host (`decode_svg_of_real_icon`: libreoffice/gvim; inválido e tamanho inválido rejeitados). |
| Busca de apps | nome/Genérico/palavras-chave | **provado** | Testes + `polvo-runner libre` lança o LibreOffice; `vim` (oculto) não é encontrado — correto. |
| GTK (3/4) | Thunar, Epiphany etc. | **não testado** | Nenhum app GTK instalado neste host (só LibreOffice, que usa VCL GTK3 mas não foi exibido — sem display). Thunar/Epiphany não existem aqui. |
| Qt | — | **não testado** | Nenhum app Qt neste host. |
| Flatpak | via .desktop + portal | **não testado** | Sem `flatpak`, sem `/var/lib/flatpak`, sem apps Flatpak neste host. O catálogo lê o export Flatpak, mas não há o que ler aqui. |
| XWayland / apps X11 | via Niri + xwayland-satellite | **não testado** | Sem binário `Xwayland`/`xwayland-satellite` neste host; o shell classifica `xdg_wm_base` mas não o usa. Depende do alvo. |
| D-Bus / notificações freedesktop | servidor próprio | **parcial** | Servidor `org.freedesktop.Notifications` provado no barramento privado (`server_on_private_bus`: `Notify`/`CloseNotification`/sinais); modelo (ids, replace, cap 50, agrupamento) testado. Nenhuma notificação real chegou (sem barramento da sessão aqui) e no alvo o mako detém o nome (ADR 0011). |
| Área de transferência | wl-clipboard / portal | **não implementado** | Nenhum código (`wl_data_device*` ausente do projeto) e nenhum binário `wl-copy`/`wl-paste` neste host. |
| Arrastar e soltar | — | **não implementado** | Nenhum código (`wl_data_device`/`wl_data_source` ausentes). |
| XDG Desktop Portal | gtk (+gnome fora na 0.1) | **não testado** | Nenhum binário/serviço de portal neste host (`xdg-desktop-portal*` ausente, sem `.service` no D-Bus) e nenhum código no projeto. No alvo, o portal é do sistema. |
| Múltiplos monitores | 2 saídas | **parcial** | Saída primária agora determinística (menor id de registry — antes, ordem arbitrária do `HashMap`); `OutputInfo` multi-saída com testes de máquina de estado. 2 monitores reais, escalas diferentes por saída e troca de saída em tempo de execução: **não testados** (sem compositor aqui). |
| Escalas / HiDPI | 1.0, 1.25, 1.5, 2.0 | **parcial** | Escala fracionária implementada (`wp_fractional_scale_v1` + `wp_viewporter`, ADR 0014): conversão 1/120, `effective_scale`, `set_scale_factor` no trait (software + GLES), refresh de escala em `resize_if_needed`, `logical_size` corrigido para escalas < 1, `set_buffer_scale` no fallback inteiro — tudo com testes. Nenhum `preferred_scale` real chegou e nenhum quadro foi apresentado (sem compositor). |
| Suspensão / retomada | — | **não testado** | Nenhum código escuta `PrepareForSleep` nem inibe suspensão; neste host nem `/sys/power` existe e `loginctl` falha sem barramento. Comportamento esperado (a provar): `configure` após retomar → redesenho via `resize_if_needed`. |

## Inventário real deste host (2026-12-08)

Apps `.desktop` (6 arquivos, 1 visível):

| id | Nome | Visível? | Motivo / verificação |
|---|---|---|---|
| `libreoffice-startcenter` | LibreOffice | sim | `--list` o mostra; `--id` lança (exit 0); `soffice.bin` vivo ≥ 10 s, RSS ~94 MB, sem display |
| `vim` | Vim | não | `TryExec=vim` sem `/usr/bin/vim` — escondido corretamente |
| `qemu` | QEMU | não | `NoDisplay=true` |
| `python3.12` | Python (v3.12) | não | `NoDisplay=true` |
| `openjdk-21-java` | OpenJDK Java 21 Runtime | não | `NoDisplay=true` |
| `libreoffice-xsltfilter` | LibreOffice XSLT based filters | não | `NoDisplay=true` |

Serviços/binários ausentes neste host (verificado): Niri,
`wl-copy`/`wl-paste`, `xdg-desktop-portal*`, `flatpak`,
`Xwayland`/`xwayland-satellite`, `foot`, Thunar, Epiphany,
NetworkManager, BlueZ, PipeWire, UPower, `mako`, `/dev/dri`,
`/sys/power`, barramento D-Bus da sessão
(`DBUS_SESSION_BUS_ADDRESS` vazio, sem `/run/user/*`).
Presentes: `dbus-daemon` 1.14.10 (usado nos testes com barramento
privado), `loginctl` (sem barramento — falha), fontes DejaVu/
Liberation/Noto, ícones hicolor do LibreOffice (PNG + SVG).

Hardware de referência para os testes no alvo: i3 1ª geração /
Ironlake (OpenGL 2.1), 1 monitor e depois 2 monitores.
