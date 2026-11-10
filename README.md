# SatWebReceiver

Plataforma de recepção, decodificação, processamento e visualização de imagens e dados de satélites
meteorológicos com receptores SDR, operada inteiramente por interface web.

A aquisição de sinais, a decodificação, a reconstrução de imagens e o armazenamento acontecem na
máquina onde o software está instalado; o operador administra a estação pelo navegador.

## Estado atual

**Fase 0 — Fundação e governança.** O repositório contém regras de desenvolvimento, arquitetura
inicial, decisões registradas, requisitos por área e o plano de tarefas. Ainda não há código de
aplicação nem funcionalidade de recepção.

Andamento: tasks/INDEX.md. Plano de fases e versões:
[docs/development/roadmap.md](docs/development/roadmap.md).

## Objetivos

- Estação meteorológica SDR completa em uma única aplicação, sem programas auxiliares.
- Primeiro pipeline completo: GOES-R HRIT (funcionalidades de `goesrecv`, `goeslrit` e `goesproc`).
- Arquitetura modular para novos satélites, protocolos e receptores.
- Plataformas de 64 bits: Raspberry Pi 3/4/5 (Linux ARM64), Linux x86_64 e Windows x86_64.
- Receptores prioritários: Airspy Mini, Airspy, RTL-SDR Blog V3 e PlutoSDR.

## Tecnologias

Backend em Rust (Tokio, Axum, Serde, Tracing, SQLite); frontend em React, TypeScript e Vite;
comunicação por REST e WebSocket; configuração em `satwebreceiver.json`. Decisões e justificativas:
[docs/architecture/decisions/INDEX.md](docs/architecture/decisions/INDEX.md).

## Documentação

- AGENTS.md — regras permanentes de desenvolvimento (leitura obrigatória).
- [docs/INDEX.md](docs/INDEX.md) — índice da documentação técnica e de usuário.
- tasks/INDEX.md — tarefas pendentes, bloqueadas e concluídas.

## Licença

A licença principal está em definição: a proposta registrada é GPL-3.0-or-later
([ADR-007](docs/architecture/decisions/ADR-007-project-license.md)) e aguarda validação. Nenhum código
de terceiros é incorporado antes dessa definição. Estratégia de conformidade:
[docs/compliance/licensing.md](docs/compliance/licensing.md).
