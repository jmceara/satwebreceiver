# Requisitos — plugins e satélites

## Objetivo

Adicionar suporte a novos satélites sem reescrever o núcleo. Cada protocolo ou família de
transmissão tem um plugin ou módulo especializado.

## Estratégia

- Começar com plugins internos, compilados junto com a aplicação.
- Interfaces versionadas, preparando a possibilidade futura de plugins externos.
- Não implementar carregamento dinâmico de bibliotecas antes de existir necessidade real.

## Informações obrigatórias de cada plugin

Identificador, nome, versão, descrição, protocolo, satélites suportados, capacidades, requisitos de
hardware, parâmetros de configuração, pipelines disponíveis, formatos de saída, dependências e
compatibilidade.

## Satélites e protocolos previstos (implementação progressiva)

GOES-R HRIT (primeiro), GOES GRB, GOES GVAR, HimawariCast, GK-2A, NOAA APT, NOAA HRPT, Meteor LRPT e
outros sistemas LRIT/HRIT. A lista não é limitadora: a arquitetura permite novos protocolos e
formatos.

## Perfis de satélite

- Características do satélite são separadas das características do protocolo: um mesmo protocolo
  pode ser usado por satélites diferentes.
- Cada perfil tem parâmetros próprios e versionados.
- Informações operacionais, frequências e características de transmissão são verificadas em fontes
  técnicas confiáveis e atualizadas, com fonte e data registradas no perfil.

## Pipeline Engine

Infraestrutura modular e independente de protocolo: arquitetura de pipelines, contratos de
processamento, gerenciamento de etapas, controle de execução, estados, gerenciamento de erros,
métricas e interface de gerenciamento (Fase 7).
