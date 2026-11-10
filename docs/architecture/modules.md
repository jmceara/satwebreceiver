# Arquitetura — módulos

Os 17 módulos, suas responsabilidades e de quem podem depender. Versão inicial: as assinaturas dos
contratos (traits, tipos, eventos) são definidas na tarefa 002 e, depois, mantidas em `docs/modules/`.

Os nomes de crate são a proposta inicial (`swr-` de SatWebReceiver); a tarefa 002 confirma.

| # | Módulo | Crate | Camada | Responsabilidade | Pode depender de |
|---|---|---|---|---|---|
| 1 | Application Core | `swr-core` | 0 | Tipos compartilhados, erros, estados padronizados, barramento de eventos, identificação de plataforma | — |
| 2 | SDR Hardware Abstraction Layer | `swr-sdr-hal` | 2 | Contrato único de dispositivo SDR, drivers por equipamento e fonte de arquivo IQ (reprodução) | core |
| 3 | Device Manager | `swr-device` | 2 | Descoberta, posse exclusiva do dispositivo, reconexão, estado | core, sdr-hal, config |
| 4 | Signal Processing Engine | `swr-dsp` | 2 | Blocos DSP independentes e testáveis; FFT; gravação IQ | core |
| 5 | Satellite Manager | `swr-satellite` | 3 | Perfis de satélite versionados e sua seleção | core, config |
| 6 | Plugin Manager | `swr-plugin` | 3 | Registro de plugins internos e seus metadados | core |
| 7 | Pipeline Engine | `swr-pipeline` | 3 | Montagem, execução, estados e métricas de pipelines, independente de protocolo | core, dsp, plugin |
| 8 | Decoder Engine | `swr-decoder` | 3 | Sincronização de quadros, correção de erros, pacotes, reconstrução LRIT/HRIT | core, dsp |
| 9 | Image Processing Engine | `swr-image-proc` | 3 | Operações de melhoria e composição; sempre gera derivados | core |
| 10 | Image Manager | `swr-image` | 3 | Índice, organização e consulta de imagens e produtos | core, storage, image-proc |
| 11 | Storage Manager | `swr-storage` | 1 | Layout de arquivos, SQLite, retenção, escrita segura | core, config |
| 12 | Configuration Manager | `swr-config` | 1 | `satwebreceiver.json`: esquema, validação, migração, escrita atômica, backup | core |
| 13 | Web API | `swr-api` | 4 | REST e WebSocket; serve o frontend | camadas 0–3, auth |
| 14 | Monitoring | `swr-monitor` | 1 | CPU, memória, temperatura, disco, métricas de processamento | core |
| 15 | Logging | `swr-logging` | 1 | Logs centralizados por categoria, rotação, consulta | core |
| 16 | Authentication and Authorization | `swr-auth` | 4 | Usuários, sessões, permissões, credenciais | core, config, storage |
| 17 | Frontend | `frontend/` | — | Interface web; consome somente a Web API | — |

Raiz de composição: crate binário `satwebreceiver` (`crates/app`), único ponto que conhece todos os
módulos e os conecta na inicialização.

## Regras de dependência

- Somente para baixo ou dentro da mesma camada, e apenas conforme a coluna "Pode depender de".
  Dependência nova exige atualização desta tabela na mesma alteração.
- Comunicação entre módulos da mesma camada que não podem se referenciar acontece por eventos do
  `swr-core` ou por injeção feita na raiz de composição.
- Somente `swr-sdr-hal` contém FFI de drivers SDR. Somente `swr-device` abre dispositivos.
- Somente `swr-storage` abre o banco SQLite. Somente `swr-config` lê e grava o JSON de configuração.
- Somente `swr-api` conhece HTTP e WebSocket.
- Plugins de protocolo (GOES HRIT e seguintes) vivem em crates próprios (`swr-plugin-<protocolo>`),
  dependem de `core`, `dsp`, `decoder` e `plugin`, e são registrados na raiz de composição.

## Contratos estáveis

São contratos e seguem versionamento e avaliação de consumidores antes de mudar: traits públicas dos
crates, API REST/WebSocket, esquema do `satwebreceiver.json`, esquema do SQLite, metadados de plugin
e formato dos conjuntos de dados de referência.
