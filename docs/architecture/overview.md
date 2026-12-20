# Arquitetura — visão geral (Fase 1)

## Princípio

O shell, o renderizador e os serviços não conhecem o compositor.
Eles conhecem traits e mensagens. O compositor da 1ª geração é o
Niri; o da 2ª geração será o Polvo Compositor (Smithay). Trocar um
pelo outro não reescreve shell, renderer ou serviços.

```text
┌─────────────────────────────────────────────────────┐
│ Polvo Shell (painel, dock, overview, grade, busca) │
│  crates/polvo-shell + apps/polvo-settings/runner    │
├─────────────────────────────────────────────────────┤
│ Polvo Renderer (trait)                              │
│  GLES2 (Fase 3)        │  Software (referência)     │
├─────────────────────────────────────────────────────┤
│ Polvo Wayland (cliente) │ Polvo IPC (Niri)          │
├─────────────────────────────────────────────────────┤
│ Polvo System (NM, BlueZ, PipeWire, UPower, Polkit) │
│ Polvo Session (logind) │ Polvo Config (TOML)        │
├─────────────────────────────────────────────────────┤
│ Polvo Core (erro, log, versão)                      │
└─────────────────────────────────────────────────────┘
        │  1ª geração: Niri (compositor Wayland)
        │  2ª geração (Fase 10): Polvo Compositor / Smithay
```

## Regras

1. `polvo-core` não depende de nada do sistema (só `thiserror`, `log`,
   `env_logger`, `serde_json`, `toml` para conversão de erros).
2. O shell só usa a trait `Renderer`, nunca um backend direto.
3. Backends retornam `Err`, nunca pânico, quando indisponíveis.
4. Serviço Linux ausente é estado, não erro fatal (Fase 5).
5. Configuração quebrada é erro visível, nunca padrão silencioso.
6. Nada de Electron/Chromium/web/GTK4 no renderer.
7. Sem funcionalidade falsa: o que não está implementado retorna
   `NotImplemented`/`Unsupported` com a fase, e o binário sai com
   código 1 e mensagem clara.

## Estados das fases

Ver `docs/STATUS.md` (fonte única do estado).
