# Protocolos Wayland

Nenhum protocolo vendido ainda (Fase 1). Na Fase 2, vender aqui os
XMLs necessários, com origem e licença de cada um:

- `xdg-shell` (wayland-protocols)
- `wlr-layer-shell-unstable-v1` (para painel/dock/overlay)
- `wlr-foreign-toplevel-management` (lista de janelas p/ dock/overview)
- `xdg-output`, `xdg-activation` conforme a necessidade

Regra: só vender o protocolo que a Fase 2 realmente usar, com o
gerador (`wayland-scanner` via `wayland-client`/`smithay-client-toolkit`)
configurado no build. Nada de XML copiado sem origem.
