# Requisitos — GOES-R HRIT

Primeiro pipeline completo do sistema.

## Referências obrigatórias

- Goestools: <https://github.com/lxdengar/goestools> (fork de <https://github.com/pietern/goestools>).
- SatDump: <https://github.com/SatDump/SatDump>.
- Documentação oficial do sistema GOES.

Licenças e condições de reutilização: [../compliance/licensing.md](../compliance/licensing.md).

## Objetivo de compatibilidade

Incorporar as funcionalidades de `goesrecv`, `goeslrit` e `goesproc`. O usuário não executa esses
programas separadamente.

## Funcionalidades (implementação progressiva, documentadas individualmente)

Recepção; demodulação; sincronização; correção de erros; decodificação; reconstrução de pacotes;
reconstrução LRIT/HRIT; processamento de imagens; processamento de mensagens; processamento de
EMWIN; armazenamento; recuperação de arquivos incompletos, quando possível.

## Estratégia

Não reescrever tudo do zero sem necessidade. Primeiro estudar o Goestools e identificar: algoritmos,
formatos, estruturas de dados, protocolos, fluxos de processamento, funcionalidades e dependências.

Para cada componente, avaliar se será: portado diretamente; reimplementado em Rust; integrado por
biblioteca nativa; ou substituído por alternativa tecnicamente superior. Substituições são
progressivas.

## Validação

Comparar com resultados de referência. Testes com: arquivos IQ, pacotes conhecidos, arquivos
LRIT/HRIT, imagens reconstruídas, casos de erro e transmissões incompletas. A implementação não é
considerada funcional apenas porque compila.

## Satélites

- O código não é acoplado ao GOES-16: o protocolo GOES-R HRIT é implementado de forma genérica.
- GOES-16, GOES-18 e GOES-19 têm perfis próprios.
- A situação operacional de cada satélite é verificada antes de definir configurações de recepção.
- A arquitetura permite usar satélites diferentes conforme a disponibilidade de transmissão.

## Situação operacional (informativa; reverificar antes de criar os perfis)

Levantamento de 2026-11-10 em fontes públicas, sem confirmação direta na página de estado da NOAA
nessa data:

| Satélite | Papel | Observação |
|---|---|---|
| GOES-19 | GOES-East (operacional desde abril de 2025) | Transmite HRIT/EMWIN |
| GOES-18 | GOES-West | Transmite HRIT/EMWIN |
| GOES-16 | Reserva em órbita | Não considerar fonte de transmissão sem verificar |

Enlace HRIT/EMWIN publicado: 1694,1 MHz. Fontes: página de estado do OSPO/NOAA
(<https://www.ospo.noaa.gov/Operations/GOES/status.html>), página EMWIN do NWS
(<https://www.weather.gov/emwin>) e base OSCAR da OMM. Parâmetros de modulação e de quadro são
levantados no lote L066 a partir da documentação oficial e do Goestools.
