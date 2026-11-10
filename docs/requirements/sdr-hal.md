# Requisitos — SDR Hardware Abstraction Layer

## Objetivo

Camada independente de gerenciamento dos receptores (SDR-HAL). O restante do sistema não depende de
fabricante ou modelo.

## Equipamentos prioritários

1. Airspy Mini · 2. Airspy · 3. RTL-SDR Blog V3 · 4. PlutoSDR.

Bibliotecas a avaliar: libairspy, librtlsdr, libiio, SoapySDR e outras específicas quando
necessário. Direção: drivers nativos para os equipamentos principais e SoapySDR como alternativa
para dispositivos adicionais; decisão definitiva fundamentada em testes de compatibilidade e
desempenho ([ADR-009](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md)).

## Interface padronizada

Operações do contrato comum: Discovery, Connect, Disconnect, Configure, SetFrequency, SetSampleRate,
SetBandwidth, SetGain, SetAGC, SetBiasTee, StartStream, StopStream, ReadSamples, GetCapabilities,
GetDeviceStatus.

Cada dispositivo informa suas capacidades reais. Suporte a recurso inexistente não é simulado.

## Bias-T

Quando suportado pelo equipamento: identificar o suporte; permitir ativação e desativação; informar
limitações; impedir comandos incompatíveis; exibir o estado real. Não presumir que todo equipamento
possua Bias-T.

## Recursos adicionais

Detecção automática; identificação de fabricante e modelo; controle de dispositivos ocupados;
reconexão automática; tratamento de desconexão inesperada; monitoramento de temperatura quando
disponível; monitoramento de perdas de amostras; configurações específicas por equipamento.

O gerenciamento do dispositivo é centralizado, evitando acessos concorrentes ao mesmo SDR.

## Testes

Driver simulado e driver de arquivo IQ para testes sem hardware; testes com hardware real marcados
separadamente ([../development/testing.md](../development/testing.md#hardware-dois-níveis)).
