# ADR-002 — Monólito modular em workspace Cargo

- **Estado:** Aceita
- **Data:** 2026-11-10

## Contexto

A estação roda em uma única máquina, muitas vezes um Raspberry Pi 3 com 1 GB de memória. O sistema
tem 17 módulos com responsabilidades distintas e precisa evoluir por anos sem reescritas, com
tarefas pequenas e independentes.

## Decisão

- Um único processo e um único binário.
- Workspace Cargo com um crate por módulo ([../modules.md](../modules.md)). O limite de crate impõe
  em tempo de compilação a direção das dependências e a visibilidade dos contratos.
- Camadas com dependências apenas para baixo; o crate binário é a única raiz de composição.
- Plugins de protocolo são crates internos compilados com a aplicação, registrados na raiz de
  composição, com contrato de metadados versionado. Sem carregamento dinâmico de bibliotecas até
  existir necessidade real.
- Microserviços só com necessidade comprovada e nova ADR.

## Consequências

- Implantação simples (um executável) e comunicação entre módulos sem serialização.
- Uma falha grave em qualquer módulo afeta o processo; por isso o isolamento de falhas é feito por
  threads, filas e tratamento de erros ([../data-flow.md](../data-flow.md)), e a recuperação após
  encerramento inesperado é requisito.
- Tempo de compilação cresce com o número de crates; mitigado por compilação incremental.

## Alternativas consideradas

- Crate único com módulos: mais simples, mas não impede dependências circulares nem acesso indevido
  a estruturas internas.
- Processos separados (aquisição × aplicação): isolaria falhas, mas adiciona IPC, cópia de amostras e
  complexidade operacional em hardware limitado. Pode ser reavaliado se medições mostrarem necessidade.
