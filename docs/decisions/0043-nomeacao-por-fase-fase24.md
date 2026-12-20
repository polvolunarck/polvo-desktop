# ADR 0043 — ISO e release nomeadas pela fase (Fase 24)

Data: 2026-12-11. Pedido do usuário (21:47 -03): de agora em
diante, usar o número da fase em vez da versão no nome da ISO
e da release no GitHub (ex.: "ISO da Fase 23" em vez de
"v0.2-candidate"). Autorização da fase: 21:48 -03.

## Decisão

A fonte do número da fase é um arquivo `FASE` na raiz do repo
`polvolunarck/polvo-OS`, contendo só o número (valor inicial
`24`, commit `a428aff3c328fff9f55acf36305ebfab79289877`,
enviado pela Contents API e conferido na leitura de volta).
O workflow lê o arquivo num passo próprio ("Read phase (FASE
file)", logo após o Checkout), valida que é só dígitos —
se faltar ou for inválido, o build para com erro explícito,
em vez de publicar ISO com nome errado — e exporta `FASE` e
`ISO_NAME=polvo-os-fase<N>.iso` para os passos seguintes:

- ISO publicada: `polvo-os-fase<N>.iso` (o live-build gera
  `live-image-amd64.hybrid.iso`; o workflow renomeia antes
  do checksum, para o `SHA256SUMS` apontar ao nome final).
- Título da release: `Polvo OS — Fase <N>`.
- Artefato do Actions: `polvo-os-fase<N>`.
- Corpo da release: primeira linha "Polvo OS — Fase <N>
  (build candidata para testes)"; a seção "O que mudou"
  continua listando os commits (Fase 23, sem regressão) e o
  passo "Install git for checkout" continua antes do
  Checkout (causa raiz do `git log`, Fase 22).
- `FASE` entra nos `paths` do trigger: mudar o número da
  fase dispara build novo e a ISO/release saem renomeadas.

## Tag de publicação: mantida (explícito)

A tag continua `v0.2-candidate`. O usuário pediu nome da ISO
e da release, não a tag. A tag é só o alvo interno rolante
da publicação: cada build atualiza a mesma release e
substitui os assets. Trocar a tag a cada fase criaria uma
release nova por fase, quebraria os links existentes
(checklist, histórico) e mexeria na lógica que protege a
release oficial v0.1 (tag `v0.1-candidate`, intocada). O que
o usuário vê — título da release e nome do arquivo — passa
a ser a fase.

## Alternativas descartadas

- **Input do `workflow_dispatch`**: build disparado por push
  não saberia a fase; e é fácil esquecer de preencher.
- **Parse da mensagem de commit**: frágil, acopla nomeação a
  convenção de texto livre.
- **Tag git por fase**: cerimônia extra a cada fase, e a tag
  de publicação teria de mudar junto (ver acima).
- **Derivar do STATUS.md**: vive no repo do Polvo Desktop,
  não no repo que o workflow clona.

O arquivo `FASE` é explícito, versionado, visível no diff e
atualizado uma vez por fase — o mesmo gesto de fechar a
fase. Custo: esquecer de atualizar nomeia a ISO com a fase
anterior (erro visível e corrigível com um commit de um
caractere, que por si dispara o rebuild renomeado).

## Estado e limite honesto

Preparado e validado nesta fase: workflow corrigido em
`docs/evidence/fase24/build-iso.yml.fase24` (cópia para o
editor web em `docs/evidence/fase24/upload/build-iso.yml`,
SHA256
`8362c468787f3120443c24f725eb216b06ea03efea63ffafc484096106867b08`),
YAML validado com parser, lógica de leitura/renomeação/
checksum simulada localmente (válido gera
`polvo-os-fase24.iso` + `SHA256SUMS` conferindo; inválido
falha com exit 1). Backup do workflow atual (idêntico ao
aplicado na Fase 22, SHA256 `f1cc1383…1989`) em
`<workspace>/backups/polvo-os-workflow-fase24-20261211/`.

NÃO provado ainda: a API bloqueia `.github/workflows`, por
isso o workflow corrigido NÃO foi aplicado nesta fase. A
prova final — ISO `polvo-os-fase24.iso` e release "Polvo
OS — Fase 24" publicadas — só fecha depois de o agente
principal aplicar o arquivo pelo editor web e o build
seguinte publicar (a aplicação em si dispara o build, pois
`.github/workflows/**` está nos paths). Ordem importa: o
arquivo `FASE` já está no repo ANTES da aplicação, para o
primeiro build com o workflow novo já encontrar a fase.
Nenhuma mudança de código no Polvo Desktop nesta fase.

## Resultado (verificação 2026-12-11 22:03–22:09 -03)

Aplicado pelo agente principal via editor web (commit
`0ebfb108bee22cc2e557a3131380b4cab8cee385`). Build #90
(run `48908748745`, 12m09s) **success**; release
"Polvo OS — Fase 24" com `polvo-os-fase24.iso`
(1.470.627.840 bytes, SHA256
`16a27f663794557909e16c6816f313399e4139533b172b448047150a273dfc44`,
conferido no disco em `<workspace>/polvo-os-test20/`),
changelog listando commits, oficial v0.1 intacta.
Divergência do desenho: o asset antigo
`live-image-amd64.hybrid.iso` (build #89) permaneceu na
pré-release — a publicação não apaga assets de nome
antigo. Limpeza fica para fase futura (manual ou no
workflow).
