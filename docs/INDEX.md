# Documentação — índice geral

Ponto de entrada da documentação. Abra o índice da seção e, dele, somente o documento necessário.
Regras de escrita: [development/documentation.md](development/documentation.md).

| Seção | Conteúdo | Consultar quando |
|---|---|---|
| [requirements/](requirements/INDEX.md) | Requisitos funcionais por área (o que o sistema deve fazer) | Antes de projetar ou implementar um módulo |
| [architecture/](architecture/INDEX.md) | Visão geral, módulos, fluxo de dados e decisões (ADRs) | Ao criar ou alterar módulos, contratos ou fluxo |
| [development/](development/INDEX.md) | Padrões, testes, documentação, roadmap | Em toda tarefa de código; ao planejar lotes |
| [frontend/](frontend/INDEX.md) | Identidade visual, componentes e navegação | Em toda tarefa de interface |
| [security/](security/INDEX.md) | Controles de segurança obrigatórios | Ao expor API, tratar arquivos, credenciais ou rede |
| [compliance/](compliance/INDEX.md) | Licenças e reutilização de código de terceiros | Antes de adicionar dependência ou portar código |
| [hardware/](hardware/INDEX.md) | Receptores SDR e particularidades | Ao trabalhar no SDR-HAL e nos drivers |
| [protocols/](protocols/INDEX.md) | Protocolos de transmissão (GOES HRIT, LRIT, EMWIN…) | Ao trabalhar em demodulação e decodificação |
| [modules/](modules/INDEX.md) | Documentação específica de cada módulo implementado | Ao alterar um módulo existente |
| [operations/](operations/INDEX.md) | Instalação, configuração, backup, diagnóstico | Ao alterar instalação ou operação |
| [user-guide/](user-guide/INDEX.md) | Instruções para o operador, sem programação | Ao alterar algo visível ao operador |

Relações: `requirements/` diz **o quê**; `architecture/` diz **como se organiza**; `modules/` diz
**como cada parte foi feita**; `user-guide/` diz **como se usa**.
