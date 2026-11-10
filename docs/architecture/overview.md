# Arquitetura — visão geral

## Modelo

Monólito modular ([ADR-002](decisions/ADR-002-modular-monolith.md)): um único processo, um único
binário, organizado como workspace Cargo com um crate por módulo. O frontend é uma aplicação React
compilada para arquivos estáticos e servida pelo próprio binário. Sem microserviços.

```
                    Navegador (React + TypeScript)
                          │  REST + WebSocket
┌─────────────────────────┴───────────────────────────────────────┐
│ Camada 4  Web API · Authentication and Authorization            │
├─────────────────────────────────────────────────────────────────┤
│ Camada 3  Satellite Manager · Plugin Manager · Pipeline Engine  │
│           Decoder Engine · Image Processing · Image Manager     │
├─────────────────────────────────────────────────────────────────┤
│ Camada 2  Device Manager · SDR-HAL · Signal Processing Engine   │
├─────────────────────────────────────────────────────────────────┤
│ Camada 1  Configuration · Storage · Logging · Monitoring        │
├─────────────────────────────────────────────────────────────────┤
│ Camada 0  Application Core (tipos, erros, estados, eventos)     │
└─────────────────────────────────────────────────────────────────┘
        SDR (USB/rede)                     Disco (JSON, SQLite, arquivos)
```

## Princípios

1. **Dependências apontam para baixo.** Um módulo usa apenas camadas inferiores ou a própria, por
   contratos públicos (traits e tipos). Sem dependências circulares; sem acesso a estruturas internas
   de outro módulo. O binário (`app`) é a raiz de composição: só ele conhece todos os módulos.
2. **Aquisição isolada.** A aquisição IQ é separada de todo processamento posterior e nunca espera
   por ele ([ADR-003](decisions/ADR-003-acquisition-processing-separation.md), [data-flow.md](data-flow.md)).
3. **Independência de fabricante.** O restante do sistema fala com o SDR-HAL, não com drivers
   ([ADR-009](decisions/ADR-009-sdr-hal-native-drivers.md)).
4. **Protocolo separado de satélite.** Plugins implementam protocolos; perfis descrevem satélites.
   Plugins são internos, compilados com a aplicação, com contrato versionado.
5. **Interface é cliente.** O frontend só conhece a API REST/WebSocket. Toda operação rotineira é
   possível pela interface web.
6. **Honestidade de estado.** Cada módulo expõe um dos estados padronizados
   ([../frontend/navigation.md](../frontend/navigation.md#estados-padronizados)); nada é simulado.
7. **Adaptação ao hardware.** A aplicação detecta a plataforma e aplica um perfil de desempenho
   ([../requirements/platforms.md](../requirements/platforms.md)); sob carga, degrada na ordem definida
   em [data-flow.md](data-flow.md#degradação-controlada).
8. **Seguro por padrão.** Escuta local; acesso remoto exige configuração explícita
   ([../security/baseline.md](../security/baseline.md)).

## Persistência

`satwebreceiver.json` é a fonte das configurações; SQLite guarda metadados, históricos e índices;
imagens, arquivos LRIT/HRIT e gravações IQ são arquivos independentes
([ADR-006](decisions/ADR-006-persistence.md)).

## Estrutura de diretórios prevista

```
crates/      um crate por módulo (ver modules.md)
frontend/    aplicação React + TypeScript + Vite
docs/        documentação modular
tasks/       tarefas pendentes e concluídas
tests/       testes de integração e dados de referência
```

A criação efetiva dos diretórios de código ocorre na Fase 1 (lote L001).
