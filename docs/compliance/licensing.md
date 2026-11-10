# Estratégia de licenciamento

## Situação

A licença principal proposta é **GPL-3.0-or-later** e aguarda validação
([ADR-007](../architecture/decisions/ADR-007-project-license.md)). Até a aceitação: não há arquivo
`LICENSE` e **nenhum código de terceiros pode ser incorporado**. Estudar código de terceiros para
entender algoritmos, formatos e protocolos é permitido.

## Procedimento para reutilizar código

Antes de portar, adaptar ou copiar qualquer trecho:

1. Identificar a origem (repositório, arquivo, versão ou commit).
2. Identificar a licença do arquivo e do projeto.
3. Verificar a compatibilidade com a licença do projeto.
4. Preservar os avisos obrigatórios (copyright, texto de licença).
5. Preservar as atribuições.
6. Registrar as modificações feitas.
7. Registrar as obrigações de distribuição.

O registro vai no inventário de terceiros e no cabeçalho do arquivo que recebeu o código. Não copiar
código indiscriminadamente. Licenças copyleft são avaliadas caso a caso.

A mesma verificação vale para cada dependência nova (crate, pacote do frontend, biblioteca nativa),
inclusive suas dependências transitivas; a CI verifica licenças automaticamente (`cargo deny`).

## Inventário inicial de referências

Licenças verificadas em 2026-11-10 nos repositórios oficiais. Reverificar ao incorporar.

| Projeto | Licença | Uso previsto | Observações |
|---|---|---|---|
| Goestools (`pietern/goestools`; fork `lxdengar/goestools`) | BSD-2-Clause | Referência principal de GOES HRIT; candidato a porte | Suas dependências têm licenças próprias, a analisar individualmente no lote L065 |
| SatDump (`SatDump/SatDump`) | GPL-3.0 | Referência de algoritmos e pipelines | Código derivado só é possível com o projeto sob GPL-3.0 |
| librtlsdr (`osmocom/rtl-sdr`) | GPL-2.0 | Driver RTL-SDR | Ligada ao binário: condiciona a licença de distribuição |
| libairspy (`airspy/airspyone_host`) | A confirmar | Drivers Airspy e Airspy Mini | Licença não identificada automaticamente; ler os arquivos do repositório |
| libiio (`analogdevicesinc/libiio`) | LGPL-2.1 | Driver PlutoSDR | Preferir ligação dinâmica |
| SoapySDR (`pothosware/SoapySDR`) | BSL-1.0 | Driver opcional | Módulos de dispositivo têm licenças próprias |
| Tema `fearp/laravel-fearp-theme` | MIT (declarada) | Tokens e estilos da interface | Confirmar titular e texto da licença; manter aviso ao portar |
| Fontes Sora, Manrope, JetBrains Mono | A confirmar (distribuídas como fontes abertas) | Tipografia | Verificar a licença de cada fonte ao incorporar |

Bibliotecas DSP e demais dependências entram neste inventário quando forem escolhidas (tarefa 003).

## Documentação oficial e dados

Documentação oficial do sistema GOES e dados orbitais são fontes de consulta; ao reproduzir tabelas
ou parâmetros, citar a fonte e a data.

## Pendências (tarefa 009)

- Validação da licença principal pelo responsável e adição do `LICENSE`.
- Cabeçalhos SPDX e arquivo de avisos de terceiros.
- Confirmação das licenças marcadas como "A confirmar".
- Configuração da verificação automática de licenças na CI.
