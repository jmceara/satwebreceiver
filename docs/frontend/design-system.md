# Design System

Tokens e regras visuais da interface. Origem: tema do projeto de referência
([visual-reference.md](visual-reference.md)). Mudança de identidade exige ADR.

## Regra central

Nenhum componente usa cor ou medida crua: sempre `var(--token)`. O tema claro é o `:root`; o escuro
sobrescreve em `:root[data-theme="dark"]`.

## Cores

| Token | Claro | Escuro | Uso |
|---|---|---|---|
| `--bg` | `#F4F6FA` | `#0B0E14` | Fundo da página |
| `--surface` | `#FFFFFF` | `#12161F` | Cartões, menu, modais |
| `--surface-2` | `#EEF1F6` | `#1B2130` | Campos, item ativo, realce |
| `--surface-3` | `#E4E8F0` | `#232B3D` | Realce secundário |
| `--border` | `#DDE2EB` | `#262E3E` | Bordas |
| `--border-soft` | `#E7EAF1` | `#1A2030` | Divisórias internas |
| `--text` | `#2A363B` | `#E8EBF1` | Texto principal |
| `--text-muted` | `#5B6472` | `#8B93A8` | Texto de apoio |
| `--text-faint` | `#616A7B` | `#8189A0` | Rótulos discretos |

Acentos — um por papel semântico. Variante `-fg` para texto colorido; `-solid` para fundo com texto
branco; o acento puro só para ícones, bordas e preenchimentos.

| Papel | Token | Claro | `-fg` claro | Escuro | `-fg` escuro |
|---|---|---|---|---|---|
| Informação / principal | `--acc-info` | `#258CCD` | `#1A6596` | `#63A7DA` | `#9CCBEE` |
| Sucesso | `--acc-success` | `#17925F` | `#0F6B43` | `#3ECF8E` | `#7FE8B9` |
| Atenção | `--acc-attention` | `#A9720A` | `#7F5406` | `#F0B22C` | `#F6C863` |
| Identidade | `--acc-identity` | `#AE3A83` | `#8E2E6A` | `#DD52A8` | `#EC8CC7` |
| Erro | `--acc-error` | `#C93348` | `#A9283A` | `#F2596B` | `#F68C99` |

Sólidos no tema claro: `--acc-info-solid` `#1D6EA2`, `--acc-success-solid` `#0F6B43`,
`--acc-attention-solid` `#7F5406`; no escuro, o próprio acento. Texto sobre acento: `--on-accent`
(`#FFFFFF` claro, `#0A0D12` escuro). Sobreposição: `--overlay`. Fundos tingidos usam
`color-mix(in srgb, var(--acc-X) 10–14%, …)`.

## Tipografia

| Token | Família | Uso |
|---|---|---|
| `--font-display` | Sora | Títulos (`h1`–`h4`), títulos de cartão e modal |
| `--font-body` | Manrope (variável) | Interface e texto |
| `--font-mono` | JetBrains Mono | Números, medidas, frequências, códigos |

Corpo: 15 px, altura de linha 1,55. Título de página 26 px/700; título de cartão 16 px/700; rótulo
de campo 12,5 px/600; cabeçalho de tabela e rótulo de indicador 10,5–11 px/700 em maiúsculas com
espaçamento entre letras; valor de indicador 30 px mono. Fontes servidas pela aplicação, sem CDN.

Valores operacionais (frequência, taxa de amostragem, SNR, contadores) usam sempre a fonte mono,
com unidade explícita.

## Medidas

- Espaçamento: `--space-1` 4 · `-2` 8 · `-3` 12 · `-4` 16 · `-5` 20 · `-6` 24 · `-8` 32 · `-10` 40 ·
  `-12` 48 (px).
- Raios: `--radius-sm` 8 px (campos, botões, itens de menu) · `--radius` 10 px (alertas) ·
  `--radius-lg` 16 px (cartões, modais) · `--radius-pill` 999 px (selos, busca).
- Sombras: `--shadow` (cartões) e `--shadow-lg` (modais, gaveta, avisos).
- Foco: `--focus-ring`, anel duplo visível sobre qualquer fundo. Nunca remover.
- Menu lateral: `--rail-width` 252 px.

## Temas

Claro é o padrão. A escolha de cada pessoa fica no navegador e é aplicada antes da primeira pintura.
Para operação prolongada e noturna o tema escuro deve receber o mesmo cuidado que o claro: todo
componente é verificado nos dois.

## Responsividade

Mobile-first. Pontos de quebra: 1040 px (reduz margens e grades de indicadores), 880 px (menu vira
gaveta), 640 px e 560 px (uma coluna). A página nunca rola na horizontal; tabelas e gráficos largos
rolam dentro do próprio cartão.

## Acessibilidade (WCAG 2.1 AA)

- Contraste mínimo de 4,5:1 para texto nos dois temas.
- Todo controle alcançável e operável por teclado; foco sempre visível.
- Botão só com ícone tem `aria-label` e `title`; campo tem rótulo associado; modal é `role="dialog"`
  com `aria-modal` e título.
- Link "pular para o conteúdo" e `id="main-content"` no layout.
- Estado nunca é comunicado só por cor: sempre com texto ou ícone.

## Extensões necessárias a este projeto

Não existem na referência e serão definidas, só com tokens, no lote correspondente: escala de cores
do waterfall, cores de traço do espectro (atual, pico, média, marcadores), e medidor de nível de
sinal. Cada uma é registrada aqui quando criada.
