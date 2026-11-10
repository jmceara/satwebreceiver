# ADR-009 — SDR-HAL com drivers nativos e SoapySDR opcional

- **Estado:** Proposta — a decisão definitiva depende de testes de compatibilidade e desempenho (Fase 4)
- **Data:** 2026-11-10

## Contexto

Equipamentos prioritários: Airspy Mini, Airspy, RTL-SDR Blog V3 e PlutoSDR. O sistema não pode
depender de fabricante ou modelo, precisa de controle fino (Bias-T, ganhos por estágio, detecção de
perda de amostras) e deve funcionar em Raspberry Pi 3.

## Decisão proposta

- Uma camada **SDR-HAL** define o contrato único de dispositivo
  ([../../requirements/sdr-hal.md](../../requirements/sdr-hal.md)); o restante do sistema só conhece
  esse contrato.
- **Drivers nativos** para os equipamentos prioritários: `libairspy` (Airspy e Airspy Mini),
  `librtlsdr` (RTL-SDR) e `libiio` (PlutoSDR), por FFI.
- **SoapySDR** como driver adicional e opcional para outros dispositivos.
- Cada driver é uma *feature* de compilação, para que uma plataforma sem determinada biblioteca
  continue compilando e o suporte ausente apareça como `Unsupported`.
- Um driver de **arquivo IQ** e um driver **simulado** implementam o mesmo contrato, para testes sem
  hardware.
- Cada dispositivo informa capacidades reais; recurso inexistente não é simulado.

## Consequências

- Menos camadas e menos sobrecarga no caminho de amostras; acesso direto a recursos específicos.
- Mais código de integração e de compilação cruzada por biblioteca.
- `librtlsdr` é GPL-2.0, o que condiciona a licença do binário ([ADR-007](ADR-007-project-license.md)).

## Alternativas consideradas

- Somente SoapySDR: um único caminho de integração, mas dependência de módulos externos instalados,
  menor controle de recursos específicos e mais uma camada no caminho crítico.

## Para aceitar

Medir, com hardware real, perda de amostras e uso de CPU dos drivers nativos e do SoapySDR nas
plataformas-alvo (lotes L030–L036) e registrar o resultado aqui.
