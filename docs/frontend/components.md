# Componentes

Catálogo dos componentes reutilizáveis, portados do tema de referência como componentes React sobre
classes CSS ([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)). A coluna
"Estado" é atualizada quando o componente é implementado; até lá, nenhum existe.

| Componente | Classes de origem | Uso | Estado |
|---|---|---|---|
| Shell | `app-shell`, `app-main`, `app-content` | Estrutura menu + conteúdo | Planejado (L011) |
| Rail | `rail`, `nav-group`, `nav-link`, `rail-foot` | Menu lateral | Planejado (L012) |
| Topbar e trilha | `topbar`, `crumbs` | Barra superior | Planejado (L011) |
| Cabeçalho de página | `page-header` | Título, subtítulo e ações | Planejado (L011) |
| Cartão | `card`, `card-header`, `card-body`, `card-footer` | Agrupar conteúdo | Planejado (L010) |
| Botões | `button button-primary\|secondary\|ghost\|success\|danger\|danger-solid\|outline`, `button-small\|large`, `icon-button` | Ações | Planejado (L010) |
| Campo | `field`, `field-label`, `input`, `field-help`, `field-error`, `form-grid` | Formulários | Planejado (L010) |
| Interruptor | `switch` | Liga/desliga (AGC, Bias-T) | Planejado (L010) |
| Selo e etiqueta | `badge`, `chip` | Estados e marcações | Planejado (L010) |
| Alerta | `alert info\|success\|attention\|error` | Aviso em linha | Planejado (L010) |
| Aviso rápido | `toast-stack`, `toast` | Confirmação de ação, erro transitório | Planejado (L016) |
| Modal e confirmação | `modal`, `modal-backdrop`, `confirm-*` | Criar/editar; confirmar ação destrutiva | Planejado (L010) |
| Abas | `tabs`, `tab`, `section-nav` | Seções de uma tela (ex.: Configuration) | Planejado (L010) |
| Indicador | `stats`, `stat` | Números do dashboard | Planejado (L013) |
| Medidor | `meter` | Uso de CPU, memória, disco | Planejado (L013) |
| Tabela de dados | `table`, `table-toolbar`, `table-search`, `pager` | Listagens (histórico, logs, imagens) | Planejado (Fase 3) |
| Estado vazio | `empty-state` | Lista sem itens; módulo `Not Implemented` | Planejado (L016) |
| Ícone | SVG de traço, 24×24, `stroke: currentColor` | Menu e botões | Planejado (L010) |

## Regras

- **Botões:** uma ação principal por contexto (`button-primary`). Ação destrutiva usa `button-danger`
  e passa por confirmação. Botão só de ícone leva `aria-label` e `title`.
- **Formulários:** rótulo acima do campo; ajuda abaixo; erro por campo, junto ao campo; validação
  antes de salvar; campo que exige reinício ou afeta a recepção em curso é sinalizado.
- **Tabelas:** sempre dentro de cartão; paginação e ordenação no servidor; rolagem horizontal dentro
  do cartão; ações por linha à direita; estado vazio explícito.
- **Modais:** cabeçalho e rodapé fixos, corpo rolável; fecham só por ação explícita (fechar,
  cancelar, ação principal) — clique fora e Esc não fecham, para não perder edição.
- **Notificações:** aviso rápido para resultado de ação do operador; alerta em linha para condição
  persistente da tela; eventos operacionais da estação vão para o módulo Logs, não para avisos.
- **Dados em tempo real:** valor ausente aparece como "—", nunca como zero; valor estimado ou
  demonstrativo leva marcação visível.

## Componentes novos (sem equivalente na referência)

Gráfico de espectro, waterfall, medidor de sinal, visualizador de imagem com zoom e pan, comparador
de imagens e indicador de apontamento. São projetados nos lotes correspondentes, só com tokens, e
registrados nesta página.

## Ícones

A referência usa ícones SVG de traço desenhados em grade 24×24. Para o frontend React, adotar um
conjunto equivalente de licença permissiva (candidato a avaliar na tarefa 003), incorporado ao
pacote, sem CDN.
