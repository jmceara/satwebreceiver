# ADR-001 — Identidade do projeto

- **Estado:** Aceita
- **Data:** 2026-11-10

## Contexto

O projeto precisa de nome e identificadores estáveis antes de existir código: o arquivo de
configuração leva o nome do projeto e os crates, o binário e os caminhos derivam dele.

## Decisão

| Item | Valor |
|---|---|
| Nome do projeto | SatWebReceiver |
| Binário e crate principal | `satwebreceiver` |
| Arquivo de configuração | `satwebreceiver.json` |
| Prefixo dos crates | `swr-` |
| Prefixo de variáveis de ambiente | `SATWEBRECEIVER_` |

Idiomas:

- Documentação (`docs/`, `tasks/`, `AGENTS.md`, `README.md`): português do Brasil. Nomes de arquivo
  em inglês, minúsculos, com hífens.
- Código, identificadores, comentários, chaves de API e de configuração, mensagens de log e de
  commit: inglês.
- Interface: textos por catálogo de tradução, com português do Brasil e inglês desde o início. Nomes
  de módulos e estados padronizados permanecem em inglês (Dashboard, Running…).

Identidade dos artefatos: técnica, profissional e neutra, conforme a seção 7 do `AGENTS.md`.

## Consequências

- Renomear o projeto depois exige migração do arquivo de configuração e dos pacotes.
- A interface precisa de infraestrutura de tradução desde o lote do Design System.

## Alternativas consideradas

- Tudo em inglês: facilitaria contribuições externas, mas a operação e a manutenção previstas são em
  português.
- Tudo em português: identificadores e mensagens de log em português dificultam o uso de referências
  técnicas (Goestools, SatDump) e de ferramentas.
