# ADR-007 — Licença principal do projeto

- **Estado:** Aceita
- **Data:** 2026-11-10 (proposta e validação pelo responsável pelo projeto)

## Contexto

A licença precisa estar definida antes de incorporar código de terceiros. O projeto pretende estudar
e reaproveitar Goestools e SatDump e ligar-se a bibliotecas nativas de SDR. Licenças verificadas em
2026-11-10 nos repositórios oficiais:

| Componente | Licença | Efeito sobre o projeto |
|---|---|---|
| Goestools (`pietern/goestools`) | BSD-2-Clause | Permissiva: pode ser portado mantendo aviso e atribuição |
| SatDump | GPL-3.0 | Copyleft: código derivado obriga distribuição sob GPL-3.0 |
| librtlsdr (`osmocom/rtl-sdr`) | GPL-2.0 | Copyleft: ligar ao binário obriga licença compatível com GPL |
| libiio (PlutoSDR) | LGPL-2.1 | Ligação dinâmica permitida; manter possibilidade de substituição |
| SoapySDR | BSL-1.0 | Permissiva |
| libairspy (`airspy/airspyone_host`) | Não identificada automaticamente | Confirmar no repositório (tarefa 009) |
| Tema de referência (`fearp/laravel-fearp-theme`) | MIT (declarada no `composer.json`) | Permissiva; confirmar titular e arquivo de licença |

O repositório `lxdengar/goestools` indicado como referência é um fork de `pietern/goestools`, com a
mesma licença.

## Decisão

O projeto é licenciado sob **GPL-3.0-or-later**.

Motivos: o driver de RTL-SDR (equipamento prioritário) usa biblioteca GPL e é ligado ao binário, o
que já exige licença compatível com GPL para a distribuição; GPL-3.0 é a única opção que permite
portar ou derivar código do SatDump; é compatível com BSD-2-Clause, MIT, BSL-1.0 e LGPL-2.1.

## Consequências

- Quem distribuir binários deve oferecer o código-fonte correspondente.
- Código próprio não poderá ser relicenciado como proprietário sem remover ou isolar as partes GPL.
- Código de terceiros só pode ser incorporado depois de concluída a tarefa 009, que adiciona o
  arquivo `LICENSE`, os cabeçalhos SPDX e o inventário de terceiros.

## Alternativas consideradas

- **MIT ou Apache-2.0:** exigiria não derivar nada do SatDump e isolar o suporte a RTL-SDR fora do
  binário distribuído (processo separado ou componente opcional compilado pelo usuário).
- **Proprietária:** mesmas restrições, mais rigorosas; inviabiliza o driver RTL-SDR embutido.
