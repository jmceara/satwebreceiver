# Requisitos — dashboard e monitoramento

O dashboard apresenta informações **reais** da estação. Estimativas não são apresentadas como
medições sem identificação explícita. Informação ainda indisponível aparece como indisponível.

## Informações gerais

Estado do sistema; tempo de funcionamento; CPU; memória; temperatura; armazenamento; espaço
disponível; sistema operacional; modelo do hardware; versão do software.

## Informações do SDR

Dispositivo conectado; fabricante; modelo; frequência; sample rate; ganho; AGC; Bias-T; estado da
recepção; SNR; RSSI (quando disponível ou calculado); qualidade do sinal; perda de amostras.

## Informações do processamento

Satélite selecionado; pipeline ativo; taxa de processamento; pacotes recebidos; pacotes perdidos;
erros de decodificação; arquivos reconstruídos; imagens recebidas; última recepção.

## Entrega progressiva

- Fase 2 (L013): dashboard inicial com as informações gerais que o backend já fornecer.
- Fase 3 (L021–L023): monitoramento do sistema, CPU, memória e armazenamento.
- Fase 4 em diante: bloco do SDR. Fase 7 em diante: bloco do processamento.

Blocos cujos dados ainda não existem aparecem com o estado `Not Implemented`.
