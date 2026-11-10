# Arquitetura — índice

Como o sistema se organiza. As decisões que sustentam estes documentos estão em
[decisions/](decisions/INDEX.md).

| Documento | Finalidade | Consultar quando |
|---|---|---|
| [overview.md](overview.md) | Modelo arquitetural, camadas e princípios | Primeiro contato; ao propor mudança estrutural |
| [modules.md](modules.md) | Os 17 módulos, responsabilidades e dependências permitidas | Ao criar módulo ou dependência entre módulos |
| [data-flow.md](data-flow.md) | Caminho das amostras do SDR à interface; filas, backpressure e prioridades | Ao tocar em aquisição, DSP, filas, WebSocket de dados |
| [decisions/INDEX.md](decisions/INDEX.md) | Lista das ADRs | Antes de contrariar ou revisar uma decisão |

Planejado (tarefa 002): `threading.md` — modelo de threads e runtime; contratos detalhados em `modules.md`.

Relações: requisitos em [../requirements/](../requirements/INDEX.md); documentação de cada módulo
implementado em [../modules/](../modules/INDEX.md).
