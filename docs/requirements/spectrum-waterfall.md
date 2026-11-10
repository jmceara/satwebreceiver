# Requisitos — Spectrum Analyzer e Waterfall

Analisador de espectro integrado ao SDR.

## Spectrum Analyzer

Espectro em tempo real; FFT configurável; Peak Hold; Average; marcadores de frequência; largura de
banda; frequência central; ajuste de ganho; ajuste de frequência; medição de SNR; identificação de
picos; visualização de clipping.

## Waterfall

Histórico visual do espectro; escala de frequência; escala de tempo; zoom; ajuste de faixa dinâmica;
pausa; marcadores; configuração de atualização.

## Desempenho

- A FFT é processada no backend.
- O frontend recebe somente os dados necessários à visualização.
- Amostras IQ completas não são transmitidas continuamente quando isso não for necessário.
- Limites de atualização configuráveis.
- Preservar CPU e memória; a visualização é assinante com perdas e nunca afeta a aquisição
  ([../architecture/data-flow.md](../architecture/data-flow.md)).
