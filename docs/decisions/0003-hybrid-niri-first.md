# 0003 — Arquitetura híbrida: Niri primeiro, Smithay depois

- Data: 2026-12-08
- Estado: aceita (definida no projeto)
- Contexto: o Polvo Desktop precisa funcionar numa instalação real
  antes de ter um compositor próprio, que é o componente mais
  arriscado do projeto.
- Decisão: 1ª geração sobre o **Niri** como compositor (janelas,
  workspaces, entrada, vídeo, XWayland). O shell/renderer/serviços
  são escritos contra traits e mensagens, sem conhecer o Niri por
  dentro. O compositor próprio (Smithay/Rust) é a Fase 10, só depois
  da 1ª geração estável.
- Motivo: o Niri já existe, já roda no Polvo OS 0.1 e já foi validado
  em VM e hardware real; começar pelo compositor atrasaria anos a
  primeira versão utilizável e acoplaria todo o resto a um componente
  instável.
- Consequência: o IPC do Niri (`NIRI_SOCKET`, JSON) é uma dependência
  de integração, isolada em `polvo-ipc`. A interface visual nativa
  do Niri não é usada como interface do Polvo.
