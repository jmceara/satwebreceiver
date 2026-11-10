# Política de testes

Versão inicial. A tarefa 007 detalha ferramentas, formato dos dados de referência e a configuração
da CI.

## Princípios

- Toda funcionalidade nasce com testes; testes não ficam para o final.
- Toda correção de bug inclui um teste de regressão que reproduz o problema.
- Testes existentes não são removidos nem desativados para fazer a compilação passar. Remoção exige
  justificativa registrada na tarefa.
- Uma funcionalidade não está pronta porque compila.

## Tipos de teste (conforme aplicável)

Unitários, integração, ponta a ponta (E2E), regressão, contrato, baseados em propriedades, *fuzz*,
desempenho, estresse e segurança.

| Área | Ênfase |
|---|---|
| Blocos DSP | Unitários com sinais sintéticos; propriedades; desempenho |
| Decodificadores e analisadores de pacotes | Vetores conhecidos; *fuzz* (entrada vem do ar e é hostil por natureza) |
| SDR-HAL | Contrato único executado contra driver simulado e driver de arquivo IQ |
| Configuração | Validação, migração, escrita atômica, recuperação de arquivo inválido |
| Web API | Contrato REST/WebSocket; autorização; limites |
| Frontend | Componentes; integração; E2E com Playwright; acessibilidade |

## Ferramentas

- Rust: `cargo fmt`, `cargo clippy`, `cargo test`, `cargo audit`, `cargo deny`.
- Frontend: ESLint, TypeScript em modo estrito, testes unitários e de componentes, Playwright (E2E).

## Hardware: dois níveis

**Nível 1 — automatizado, sem hardware (roda sempre na CI):** mocks, simuladores, arquivos IQ,
dados de referência, testes de protocolo e testes de driver com interface simulada.

**Nível 2 — hardware real (execução manual e registrada):** Airspy, Airspy Mini, RTL-SDR Blog V3 e
PlutoSDR. Esses testes são marcados separadamente (ignorados por padrão e habilitados por opção
explícita) e nunca bloqueiam a CI.

Compatibilidade física só é declarada após o teste de nível 2 correspondente, com registro de
equipamento, plataforma, data e resultado em `docs/hardware/`.

## Dados de referência

- Gravações IQ permitem reproduzir uma recepção para desenvolvimento, depuração, comparação de
  algoritmos, validação de desempenho e regressão. O sistema não depende só de transmissões reais.
- Cada conjunto tem metadados (origem, satélite, frequência, taxa de amostragem, formato, data) e
  resultados esperados. Formato de metadados candidato: SigMF (decidir na tarefa 007).
- Conjuntos pequenos (pacotes, quadros, arquivos LRIT/HRIT, imagens esperadas) ficam no repositório
  em `tests/data/`. Gravações IQ grandes ficam fora do Git, com local e soma de verificação
  documentados.
- Para GOES HRIT, comparar com resultados de referência usando: arquivos IQ, pacotes conhecidos,
  arquivos LRIT/HRIT, imagens reconstruídas, casos de erro e transmissões incompletas.

## Integração contínua

Plataforma: GitHub Actions. Validações: formatação, lint, compilação, testes unitários, testes de
integração aplicáveis, verificação de dependências, auditoria de segurança e verificação de
documentação (links dos índices).

Matriz: Linux x86_64, Linux ARM64 e Windows x86_64. Suporte a uma plataforma não é declarado porque
o código compila em outra.

Todo relatório de testes (na CI e no "Registro de execução" das tarefas) distingue:

| Categoria | Significado |
|---|---|
| Executado | Rodou; informar aprovado ou reprovado |
| Não executado | Não rodou; informar o motivo |
| Bloqueado | Depende de algo indisponível |
| Exige hardware real | Teste de nível 2 pendente |

Nenhuma alteração é aprovada com falha não justificada nos testes obrigatórios.
