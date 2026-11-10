# Análise da referência visual (`gerencia_eventos`)

Análise realizada em 2026-11-10, limitada aos arquivos de layout e tema. Não é necessário repeti-la:
os padrões adotados estão em [design-system.md](design-system.md), [components.md](components.md) e
[navigation.md](navigation.md).

## O que o projeto de referência é

Aplicação Laravel (PHP) com páginas Blade, Alpine.js e Vite. Toda a identidade visual está em um
pacote separado e reutilizável, `packages/fearp/laravel-fearp-theme` (licença MIT declarada), feito
de CSS puro baseado em tokens, componentes Blade e pequenos módulos JavaScript. Não usa React,
framework de CSS nem biblioteca de componentes de terceiros.

## Arquivos consultados

Todos em `packages/fearp/laravel-fearp-theme/`, salvo indicação:

| Assunto | Arquivo |
|---|---|
| Tokens (cores, tipografia, espaçamento, raios, sombras) | `resources/css/tokens.css` |
| Base e utilitários | `resources/css/base.css` |
| Estrutura da área autenticada | `resources/css/layouts/shell.css`, `resources/views/master.blade.php` |
| Menu lateral | `resources/css/components/rail.css`, `resources/views/components/rail.blade.php` |
| Barra superior e trilha | `resources/css/components/topbar.css` |
| Botões, formulários, cartões, selos, avisos, abas | `resources/css/components/{buttons,form,card,badge,alert,tabs}.css` |
| Tabelas | `resources/css/components/data-table.css` |
| Modais e confirmação | `resources/css/components/modal.css` |
| Notificações | `resources/css/components/toast.css` |
| Indicadores | `resources/css/components/stat.css` |
| Regras de layout e de navegação | `docs/rules/layout-theme.md`, `docs/rules/navigation.md` (raiz do projeto) |

Outros componentes existentes no tema e não analisados em detalhe: `meter`, `bar-chart`, `steps`,
`switch`, `popover`, `file-upload`, `empty-state`, `segments`, `multiselect`. Consultar o arquivo
correspondente apenas quando o componente for implementado.

## Padrões identificados

1. **Estrutura:** grade de duas colunas — menu lateral fixo de 252 px e conteúdo; barra superior
   fixa com trilha de navegação; conteúdo em pilha vertical de cartões.
2. **Menu:** itens de topo e grupos recolhíveis; cada item tem ícone; só o ícone recebe a cor do
   grupo; rodapé com conta, idioma, alternância claro/escuro e versão; recolhe para só ícones no
   computador e vira gaveta abaixo de 880 px.
3. **Cores:** superfícies neutras azuladas; cinco acentos por papel semântico (info, success,
   attention, identity, error); temas claro e escuro pelos mesmos tokens.
4. **Tipografia:** Sora nos títulos, Manrope na interface, JetBrains Mono em números e códigos;
   fontes servidas pela aplicação.
5. **Formulários:** rótulo pequeno acima do campo, campo com fundo `surface-2` e cantos de 8 px,
   ajuda e erro por campo, grade de duas colunas que vira uma no celular.
6. **Tabelas:** dentro de cartão; cabeçalho em maiúsculas pequenas; busca em pílula; filtros por
   coluna; ordenação; seleção em massa; ações por linha com botões de ícone; paginação; rolagem
   horizontal dentro do cartão, nunca da página.
7. **Notificações:** avisos rápidos empilhados no canto inferior direito com faixa colorida à
   esquerda; alertas em linha por papel semântico; diálogo de confirmação para ações destrutivas.
8. **Modais:** cabeçalho e rodapé fixos, só o corpo rola; fecham apenas por ação explícita.
9. **Indicadores:** blocos com rótulo em maiúsculas pequenas e valor em fonte mono, com faixa ou
   ícone na cor do papel.
10. **Acessibilidade:** contraste WCAG AA nos dois temas, anel de foco sempre visível, link "pular
    para o conteúdo", rótulos em todo controle.

## O que não se copia

Sem relação com o sistema meteorológico: tokens e botão de Senha Única USP (`--acc-usp`,
`button-usp`), tour guiado, mapas (Leaflet), leitor de QR Code, editor de layout de certificados,
perfis "Usuário/Gerente", e todas as regras de negócio de eventos, inscrições e certificados.

## Pendências

- O tema declara licença MIT no `composer.json`, mas não foi localizado arquivo de licença no
  pacote. Confirmar titular e texto antes de portar o CSS (tarefa 009).
- A cor de destaque (azul `#258CCD`) é a identidade institucional do projeto de referência. Foi
  mantida por instrução de preservar a identidade visual; a troca exigiria ADR.
