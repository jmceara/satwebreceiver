# Requisitos — plataformas e hardware

## Plataformas obrigatórias

Raspberry Pi 3, Raspberry Pi 4, Raspberry Pi 5, Linux ARM64, Linux x86_64 e Windows x86_64. Todas
com sistema operacional de 64 bits. Não há suporte a 32 bits.

## Perfis de desempenho

O sistema identifica a plataforma em que roda e adapta as configurações de desempenho. Perfis
específicos para: Raspberry Pi 3, Raspberry Pi 4, Raspberry Pi 5, computadores Linux e computadores
Windows.

Diferenças a considerar: capacidade de processamento, quantidade de núcleos, memória disponível,
instruções SIMD, largura de banda de memória, desempenho de armazenamento e recursos para
processamento paralelo.

- Não presumir que recursos do Raspberry Pi 5 existam no Raspberry Pi 3.
- A aplicação funciona adequadamente em hardware limitado, priorizando a continuidade da recepção.

## Degradação controlada

Sob carga elevada, priorizar: (1) aquisição de amostras SDR; (2) preservação dos buffers de
recepção; (3) processamento e decodificação; (4) armazenamento dos dados recebidos; (5) atualização
das informações operacionais; (6) atualizações visuais secundárias.

Recursos não essenciais podem reduzir a frequência de atualização. A interface nunca compromete a
recepção. Implementação: [../architecture/data-flow.md](../architecture/data-flow.md#degradação-controlada).

## Declaração de suporte

Suporte a uma plataforma só é declarado após validação nela própria (Fase 13); compilar em outra
plataforma não conta.
