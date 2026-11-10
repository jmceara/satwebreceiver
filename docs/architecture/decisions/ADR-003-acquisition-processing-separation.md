# ADR-003 — Aquisição IQ separada do processamento

- **Estado:** Aceita
- **Data:** 2026-11-10

## Contexto

Um receptor SDR entrega amostras em ritmo fixo. Se o consumidor atrasar, o driver perde amostras e a
decodificação perde sincronismo. Processamento, disco e interface têm latência variável, sobretudo
em hardware limitado.

## Decisão

- A aquisição roda em thread dedicada, fora do runtime assíncrono, e apenas copia blocos para
  buffers pré-alocados de um pool e os enfileira.
- Toda fila tem capacidade limitada. Fila de processamento cheia resulta em descarte **contado**
  (perda de amostras medida), nunca em bloqueio do driver nem em crescimento de memória.
- A partir da fila de processamento, os estágios aplicam backpressure entre si.
- Visualização (FFT, waterfall) e clientes WebSocket são assinantes com perdas.
- Sob carga, a degradação segue a ordem de prioridades de
  [../data-flow.md](../data-flow.md#degradação-controlada).

## Consequências

- A perda de amostras passa a ser um número visível, não um efeito colateral silencioso.
- Exige disciplina nos caminhos críticos: sem alocação, sem E/S e sem locks disputados na aquisição.
- Arquivos IQ gravados entram pelo mesmo ponto de entrada, permitindo testes reproduzíveis.

## Alternativas consideradas

- Processar no callback do driver: mais simples, porém qualquer atraso vira perda de amostras.
- Filas ilimitadas: escondem o problema até esgotar a memória.
