# ADR-008 — Documentação modular e tarefas por arquivo

- **Estado:** Aceita
- **Data:** 2026-11-10

## Contexto

O desenvolvimento é feito em sessões independentes, sem memória compartilhada, e deve consumir o
mínimo de contexto. Cada sessão precisa encontrar rapidamente o que fazer e o que ler.

## Decisão

- **Regras globais** em `AGENTS.md`, curto, com ponteiros.
- **Documentação** em `docs/`, hierárquica: um `INDEX.md` curto por seção e documentos
  especializados. Um assunto, um documento. Proibido documento único concentrador.
- **Requisitos** do produto em `docs/requirements/`, um arquivo por área, para que nenhuma tarefa
  dependa de material externo ao repositório.
- **Tarefas** em `tasks/`, um arquivo por lote de trabalho, com o modelo de `tasks/TEMPLATE.md`.
  Concluídas vão para `tasks/done/`; nunca são apagadas; parciais não são movidas.
- **Estado entre sessões** fica no "Registro de execução" da tarefa e no `tasks/INDEX.md`.
- **Numeração:** arquivos de tarefa usam numeração sequencial global (`NNN-titulo.md`). As tarefas
  001–010 são a Fase 0. Os lotes do plano de fases são identificados por `L001`–`L142` em
  [../../development/roadmap.md](../../development/roadmap.md); cada tarefa criada a partir deles cita
  os lotes que cobre. Um lote pode virar várias tarefas e lotes pequenos e contíguos podem ser
  agrupados, desde que caibam em uma sessão.
- **Classificação de modelo** por categoria (Econômico, Intermediário, Avançado), sem nome de modelo
  específico, salvo quando houver informação confiável sobre disponibilidade.

## Consequências

- Custo fixo pequeno por sessão: `AGENTS.md`, `tasks/INDEX.md`, a tarefa e os documentos que ela cita.
- Índices precisam ser mantidos a cada alteração de estado; índice desatualizado é defeito.

## Alternativas consideradas

- Arquivo único de plano e arquivo único de tarefas: simples no início, mas cresce sem limite e
  obriga cada sessão a ler tudo.
