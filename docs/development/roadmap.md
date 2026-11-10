# Roadmap — fases, lotes e versões

Sequência obrigatória de implementação. Os lotes (`L001`–`L142`) são grupos de trabalho; cada um vira
um ou mais arquivos em `tasks/` quando a fase se aproxima (regra de numeração:
[ADR-008](../architecture/decisions/ADR-008-documentation-and-task-governance.md)). As tarefas de uma
fase só são criadas depois de validada a fase anterior.

Categorias de modelo: **E** econômico, **I** intermediário, **A** avançado.

## Versões

| Versão | Objetivo | Fases |
|---|---|---|
| 0.1 | Fundação, servidor e interface | 0, 1, 2 |
| 0.2 | Dashboard e monitoramento | 3 (L021–L023) |
| 0.3 | Configurações JSON | 3 (L017–L020, L024) |
| 0.4 | Gerenciamento SDR | 4 |
| 0.5 | Spectrum e Waterfall | 5 |
| 0.6 | Aquisição IQ | 6 |
| 0.7 | Pipeline GOES HRIT | 7, 8 (L065–L070) |
| 0.8 | Decodificação e reconstrução | 8 (L071–L076) |
| 0.9 | Gerenciador de imagens | 9 |
| 0.10 | Ferramentas avançadas | 10, 11 |
| 1.0 | Primeira versão estável completa | 12–15 |

Cada versão tem: funcionalidades implementadas, testes, documentação, notas de versão,
compatibilidade conhecida e limitações conhecidas. Versão não está pronta porque compila.

## Fases e lotes

### Fase 0 — Fundação e governança · A · dificuldade alta

Tarefas 001–010 em ../../tasks/INDEX.md. Resultado: estrutura pronta para
receber novas sessões de desenvolvimento. Nenhuma funcionalidade meteorológica.

### Fase 1 — Estrutura do backend · I · média

L001 Estrutura inicial do projeto Rust · L002 Organização dos módulos · L003 Configuração de
compilação · L004 Inicialização da aplicação · L005 Sistema de logs · L006 Tratamento centralizado
de erros · L007 Configuração inicial · L008 Testes automatizados básicos.
**Resultado:** aplicação compilando e inicializando corretamente.

### Fase 2 — Interface web inicial · I · média

L009 Inicialização do frontend · L010 Design System · L011 Layout principal · L012 Menus e
navegação · L013 Dashboard inicial · L014 Comunicação REST · L015 Comunicação WebSocket · L016
Tratamento de estados e erros.
**Resultado:** interface web funcional, acessível pelo navegador.

### Fase 3 — Configuração e monitoramento · I/A · média/alta

L017 Gerenciador JSON · L018 Validação de configurações · L019 Persistência atômica · L020 Backup e
restauração · L021 Monitoramento do sistema · L022 Informações de CPU e memória · L023
Monitoramento de armazenamento · L024 Configurações pela interface.
**Resultado:** sistema configurável e monitorável pela interface web.

### Fase 4 — SDR Hardware Abstraction Layer · A · alta/muito alta

L025 Arquitetura SDR-HAL · L026 Contratos dos dispositivos · L027 Discovery · L028 Gerenciamento de
conexão · L029 Detecção de capacidades · L030 Driver RTL-SDR · L031 Driver Airspy · L032 Driver
Airspy Mini · L033 Driver PlutoSDR · L034 Gerenciamento de Bias-T · L035 Testes de hardware · L036
Testes simulados.
**Resultado:** gerenciamento de SDR disponível na interface.

### Fase 5 — Spectrum e Waterfall · A · alta

L037 Motor FFT · L038 API de espectro · L039 Spectrum Analyzer · L040 Waterfall · L041 Peak Hold ·
L042 Average · L043 Marcadores · L044 Ajuste de ganho pela interface · L045 Indicadores de qualidade.
**Resultado:** visualização real do sinal SDR em tempo real.

### Fase 6 — Aquisição e processamento IQ · A · muito alta

L046 Aquisição IQ · L047 Buffers · L048 Filas · L049 Backpressure · L050 Gerenciamento de threads ·
L051 Frequency Correction · L052 Filtering · L053 Resampling · L054 Gravação IQ · L055 Reprodução
IQ · L056 Métricas de processamento.
**Resultado:** aquisição e processamento de amostras funcionando de maneira controlada.

### Fase 7 — Pipeline Engine · A · muito alta

L057 Arquitetura de pipelines · L058 Contratos de processamento · L059 Gerenciamento de etapas ·
L060 Controle de execução · L061 Estados do pipeline · L062 Gerenciamento de erros · L063 Métricas ·
L064 Interface de gerenciamento.
**Resultado:** motor de pipelines independente do protocolo.

### Fase 8 — GOES-R HRIT · A · muito alta

L065 Estudo do Goestools · L066 Documentação do protocolo · L067 Preparação dos dados de
referência · L068 Demodulação · L069 Sincronização · L070 Correção de erros · L071 Decodificação ·
L072 Reconstrução de pacotes · L073 Reconstrução LRIT/HRIT · L074 Processamento EMWIN · L075
Processamento de imagens · L076 Testes de compatibilidade.
**Resultado:** primeira recepção e reconstrução funcional de produtos GOES-R HRIT.

### Fase 9 — Image Manager · I · média

L077 Storage Manager · L078 Índice de imagens · L079 Image Gallery · L080 Image Viewer · L081 Zoom e
navegação · L082 Filtros e organização · L083 Metadados · L084 Visualização de imagens incompletas ·
L085 Exportação.
**Resultado:** galeria funcional de imagens meteorológicas.

### Fase 10 — Image Enhancement · I/A · média/alta

L086 Ajustes básicos · L087 Brilho e contraste · L088 Gamma · L089 Histogram Equalization · L090
CLAHE · L091 Sharpen · L092 Noise Reduction · L093 LUT · L094 RGB Composition · L095 False Color ·
L096 Histórico de processamento.
**Resultado:** ferramentas de processamento e melhoria de imagens.

### Fase 11 — Antenna Alignment · A · alta

L097 Cadastro da estação · L098 Cadastro da antena · L099 Cadastro de satélites · L100 Dados
orbitais · L101 Cálculo de azimute · L102 Cálculo de elevação · L103 Indicadores de apontamento ·
L104 Monitoramento do sinal · L105 Assistente de alinhamento.
**Resultado:** ferramentas de apontamento e calibração disponíveis.

### Fase 12 — Segurança e hardening · A · alta

L106 Autenticação · L107 Autorização · L108 Gerenciamento de sessões · L109 Segurança REST · L110
Segurança WebSocket · L111 Rate Limiting · L112 Proteção de arquivos · L113 Auditoria de
dependências · L114 Hardening de rede · L115 Testes de segurança.
**Importante:** controles básicos não esperam esta fase; existem desde a fundação
([../security/baseline.md](../security/baseline.md)) e são aprofundados aqui.

### Fase 13 — Multiplataforma e otimização · A · muito alta

L116 Linux ARM64 · L117 Raspberry Pi 3 · L118 Raspberry Pi 4 · L119 Raspberry Pi 5 · L120 Linux
x86_64 · L121 Windows x86_64 · L122 Otimização de CPU · L123 Otimização de memória · L124 Testes de
desempenho · L125 Ajustes de compatibilidade.
**Resultado:** aplicação validada nas plataformas suportadas.

### Fase 14 — Empacotamento e distribuição · A · alta

L126 Build Linux · L127 Build Windows · L128 Build ARM64 · L129 Empacotamento · L130 Instalação ·
L131 Atualização · L132 Desinstalação · L133 Documentação de instalação.
**Resultado:** distribuição simplificada para o usuário final.

### Fase 15 — Estabilização e lançamento · A · alta

L134 Testes completos · L135 Testes de regressão · L136 Testes de longa duração · L137 Testes de
estresse · L138 Auditoria de segurança · L139 Auditoria de documentação · L140 Revisão de
compatibilidade · L141 Correções finais · L142 Release 1.0.
**Resultado:** primeira versão estável e documentada.

## Regras de planejamento

- Lotes pequenos, de preferência executáveis em uma única sessão; lote grande é subdividido.
- A interface evolui junto com o backend: cada módulo aparece assim que tem implementação funcional.
- Qualidade não é sacrificada para reduzir contexto; a economia vem de documentação modular, índices
  curtos, tarefas independentes, contratos estáveis, consultas direcionadas e testes automatizados.
- Funcionalidades futuras ([../requirements/future.md](../requirements/future.md)) não são
  implementadas antecipadamente.
