# Arquitetura — fluxo de dados

Regra obrigatória: a aquisição IQ é separada do processamento posterior
([ADR-003](decisions/ADR-003-acquisition-processing-separation.md)).

## Caminho das amostras

```
SDR
 │  callback/leitura do driver (thread dedicada de aquisição)
 v
IQ ACQUISITION ──────────────► contadores de perda de amostras
 │  blocos pré-alocados e reutilizados
 v
BUFFER MANAGEMENT (pool de blocos)
 │  fila limitada
 v
PROCESSING QUEUE ─────┬──────► tomada para FFT (assinante com perdas)
 │                    └──────► gravação IQ (opcional)
 v
SIGNAL PROCESSING (filtro, correção de frequência, reamostragem, demodulação)
 v
DECODING (sincronização, correção de erros, pacotes)
 v
DATA RECONSTRUCTION (arquivos LRIT/HRIT, imagens, mensagens)
 v
STORAGE (arquivos + índice SQLite)
 v
WEB INTERFACE (REST para consulta, WebSocket para tempo real)
```

## Regras

1. **A aquisição nunca bloqueia.** A thread de aquisição só copia o bloco para um buffer do pool e o
   enfileira. Não faz E/S de disco, não toma locks disputados, não aloca, não registra logs por bloco.
2. **Filas sempre limitadas.** Toda fila entre estágios tem capacidade fixa, definida pelo perfil de
   hardware. Nenhuma estrutura cresce sem limite.
3. **Fila cheia = descarte contado.** Se a fila de processamento encher, o bloco é descartado e a
   perda entra nos contadores de `Sample Loss` e `Buffer Overrun`. O driver nunca é atrasado.
4. **Backpressure a partir do processamento.** Entre estágios posteriores à fila de processamento, o
   estágio lento segura o anterior (backpressure), nunca o SDR.
5. **Visualização é assinante com perdas.** Espectro e waterfall recebem cópias decimadas; se o
   consumidor atrasar, quadros são descartados. A FFT é calculada no backend; o frontend recebe apenas
   os valores necessários ao desenho, com taxa de atualização limitada e configurável. Amostras IQ
   completas não são enviadas continuamente ao navegador.
6. **WebSocket por cliente com fila limitada.** Cliente lento perde atualizações; não acumula memória
   nem atrasa os demais.
7. **Processamento em blocos, buffers reaproveitados.** Sem alocação por amostra ou por bloco nos
   caminhos críticos.
8. **Falha isolada.** Erro em um estágio posterior não derruba a aquisição; o pipeline registra o
   erro, expõe o estado e tenta recuperar.
9. **Um dono por dispositivo.** O Device Manager centraliza o acesso; não há leitura concorrente do
   mesmo SDR.

## Degradação controlada

Sob carga elevada, preservar nesta ordem (o de baixo cede primeiro):

1. Aquisição de amostras SDR.
2. Preservação dos buffers de recepção.
3. Processamento e decodificação.
4. Armazenamento dos dados recebidos.
5. Atualização das informações operacionais.
6. Atualizações visuais secundárias.

Recursos não essenciais reduzem a frequência de atualização. A interface nunca compromete a recepção.

## Métricas obrigatórias

Buffer Overruns, Buffer Underruns, Sample Loss, Processing Latency, Throughput, CPU Utilization e
Memory Usage — medidas reais, expostas ao Monitoring e à interface.

## Reprodutibilidade

Um arquivo IQ gravado entra no mesmo ponto que o SDR (fonte de amostras alternativa do SDR-HAL), de
modo que todo o caminho posterior é exercitado de forma idêntica em testes
([../development/testing.md](../development/testing.md#dados-de-referência)).

Planejado (tarefa 002): `threading.md` com o mapa de threads, prioridades e uso do runtime Tokio.
