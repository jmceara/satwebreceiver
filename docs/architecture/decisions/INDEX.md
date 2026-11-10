# Decisões arquiteturais (ADRs) — índice

Uma decisão por arquivo. ADR aceita só muda por outra ADR que a substitua (a antiga recebe o estado
"Substituída por ADR-NNN"). Estados: **Proposta**, **Aceita**, **Substituída**, **Rejeitada**.

| ADR | Decisão | Estado |
|---|---|---|
| [ADR-001](ADR-001-project-identity.md) | Nome, identificadores e idiomas do projeto | Aceita |
| [ADR-002](ADR-002-modular-monolith.md) | Monólito modular em workspace Cargo; plugins internos | Aceita |
| [ADR-003](ADR-003-acquisition-processing-separation.md) | Aquisição IQ separada do processamento | Aceita |
| [ADR-004](ADR-004-technology-stack.md) | Pilha tecnológica | Aceita (versões na tarefa 003) |
| [ADR-005](ADR-005-frontend-visual-identity.md) | Identidade visual portada do tema de referência | Aceita |
| [ADR-006](ADR-006-persistence.md) | JSON para configuração, SQLite para metadados, arquivos para produtos | Aceita |
| [ADR-007](ADR-007-project-license.md) | Licença principal GPL-3.0-or-later | **Proposta — aguarda validação** |
| [ADR-008](ADR-008-documentation-and-task-governance.md) | Documentação modular e tarefas por arquivo | Aceita |
| [ADR-009](ADR-009-sdr-hal-native-drivers.md) | SDR-HAL com drivers nativos; SoapySDR opcional | Proposta — confirmar com testes (Fase 4) |

## Como criar uma ADR

Arquivo `ADR-NNN-titulo-curto.md` com: Estado, Data, Contexto, Decisão, Consequências e Alternativas
consideradas. Uma página. Adicionar a linha nesta tabela na mesma alteração.
