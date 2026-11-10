# Requisitos — processamento de sinais

Motor modular de processamento de sinais. Cada etapa é independente e testável.

## Componentes previstos

IQ Acquisition, DC Offset Removal, Filtering, Frequency Correction, Resampling, FFT, Demodulation,
Symbol Synchronization, Frame Synchronization, Error Correction, Packet Decoding, Stream
Reconstruction.

## Regras

- Processamento em blocos.
- Reaproveitar buffers sempre que possível.
- Evitar alocações desnecessárias em caminhos críticos.
- Aquisição separada do processamento, com buffers reutilizáveis, filas limitadas, backpressure,
  monitoramento de perda de amostras, controle de concorrência, recuperação de falhas e isolamento
  de operações críticas; sem crescimento ilimitado de memória
  ([../architecture/data-flow.md](../architecture/data-flow.md)).

## Métricas a monitorar

Buffer Overruns, Buffer Underruns, Sample Loss, Processing Latency, Throughput, CPU Utilization,
Memory Usage.

## Processamento reproduzível

- Suporte a arquivos IQ gravados, que permitem reproduzir uma recepção anterior.
- Finalidades: desenvolvimento, depuração, testes, comparação de algoritmos, validação de desempenho
  e regressão.
- Conjuntos de dados de referência com metadados e resultados esperados.
- O software não depende exclusivamente de transmissões reais para ser testado.

Política de dados de referência: [../development/testing.md](../development/testing.md#dados-de-referência).
