# Requisitos — logs e diagnóstico

Sistema centralizado de logs.

## Categorias

System, SDR, Acquisition, Processing, Decoder, Satellite, Pipeline, Storage, Image, Network,
Security, Frontend.

## Funcionalidades

Visualização em tempo real; filtros; pesquisa; níveis de log; histórico; exportação; diagnóstico de
falhas.

## Restrições

- Não registrar senhas, tokens ou informações sensíveis.
- Rotação de logs e limites de armazenamento.
- Nos caminhos críticos de recepção não há log por bloco de amostras; usam-se contadores e métricas
  ([../architecture/data-flow.md](../architecture/data-flow.md)).

## Entrega progressiva

Fase 1 (L005): sistema de logs no backend. Fase 3: módulo Logs na interface.
