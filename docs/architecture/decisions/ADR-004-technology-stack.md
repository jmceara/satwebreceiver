# ADR-004 — Pilha tecnológica

- **Estado:** Aceita (versões e bibliotecas marcadas como "candidata" são fixadas na tarefa 003)
- **Data:** 2026-11-10

## Contexto

O sistema faz processamento de sinais em tempo real em ARM64 e x86_64, em Linux e Windows, com
memória limitada, e é operado por navegador.

## Decisão

| Área | Escolha | Observação |
|---|---|---|
| Linguagem principal | Rust (edição estável) | Desempenho nativo, segurança de memória e de concorrência |
| Runtime assíncrono | Tokio | Somente para E/S e API; DSP e aquisição usam threads dedicadas |
| HTTP e WebSocket | Axum | |
| Serialização | Serde (JSON) | |
| Logs e diagnóstico | Tracing | |
| Banco de metadados | SQLite | Biblioteca de acesso: candidata (`rusqlite` com SQLite embutido) |
| FFT e DSP | Candidatas: `rustfft` e blocos próprios; bibliotecas nativas quando houver ganho medido | |
| Drivers SDR | Bibliotecas nativas por FFI ([ADR-009](ADR-009-sdr-hal-native-drivers.md)) | |
| Frontend | React + TypeScript (modo estrito) + Vite | |
| Estilo da interface | CSS próprio com tokens ([ADR-005](ADR-005-frontend-visual-identity.md)) | Sem framework de CSS |
| Gráficos em tempo real | Canvas próprio para espectro e waterfall; biblioteca de séries: candidata | Avaliar na Fase 5 |
| Testes E2E | Playwright | |
| Comunicação | REST (JSON) + WebSocket | Dados de espectro em mensagens binárias |
| Distribuição | Binário único com o frontend embutido | |
| CI | GitHub Actions | Matriz Linux x86_64, Linux ARM64, Windows x86_64 |

Outras linguagens são usadas com justificativa técnica: C/C++ para bibliotecas nativas, DSP e SDKs;
TypeScript, HTML e CSS para a interface. Bibliotecas maduras não são reimplementadas apenas para
manter uma única linguagem.

Versões de dependências são fixadas (`Cargo.lock` e `package-lock.json` versionados) e atualizadas
de forma controlada. Critérios de avaliação: [../../development/standards.md](../../development/standards.md#dependências).

## Consequências

- FFI com bibliotecas C exige cuidados de compilação cruzada para ARM64 e Windows (tratados nas
  Fases 4, 13 e 14).
- Frontend embutido implica que a compilação de lançamento depende do Node.js; a execução não.

## Alternativas consideradas

- C++ (como Goestools e SatDump): reaproveitamento direto de código, com custo de segurança de
  memória e de concorrência.
- Interface renderizada no servidor, como no projeto de referência: inadequada para espectro e
  waterfall em tempo real.

## Pendências

O ambiente em que a Fase 0 foi executada não tinha a cadeia de ferramentas Rust instalada; nenhuma
versão foi verificada por compilação. A tarefa 003 verifica versões, licenças e compatibilidade
ARM64/Windows de cada dependência.
