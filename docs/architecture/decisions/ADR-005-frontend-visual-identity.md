# ADR-005 — Identidade visual portada do tema de referência

- **Estado:** Aceita
- **Data:** 2026-11-10

## Contexto

A interface deve preservar a identidade visual e os padrões de usabilidade do projeto
`gerencia_eventos`. A análise ([../../frontend/visual-reference.md](../../frontend/visual-reference.md))
mostrou que ele não usa React nem biblioteca de componentes de terceiros: é Laravel + Blade +
Alpine.js, com um tema próprio (`fearp/laravel-fearp-theme`, licença MIT) feito de CSS puro baseado
em tokens (variáveis CSS). Não existe, portanto, biblioteca React "compatível" pronta.

## Decisão

- Portar os **tokens de design** e as **regras de estilo dos componentes** do tema de referência
  para CSS próprio do frontend, preservando nomes de tokens e classes sempre que fizer sentido.
- Implementar os componentes como componentes React finos sobre essas classes
  ([../../frontend/components.md](../../frontend/components.md)).
- Não adotar framework de CSS nem biblioteca de componentes de terceiros.
- Fontes servidas pela própria aplicação (sem CDN): a estação deve funcionar sem internet.
- Não portar o que é regra de negócio ou identidade institucional do projeto de referência (tokens
  `--acc-usp`, botão de Senha Única, tour guiado, mapas, QR Code, editor de layout).
- Mudança de identidade visual (cores, raios, tipografia, menu lateral) exige nova ADR.

## Consequências

- Fidelidade visual alta com pouco código e sem dependência pesada — relevante para o Raspberry Pi,
  que serve os arquivos, e para navegadores em equipamentos modestos.
- Os componentes precisam ser escritos e testados no projeto (acessibilidade incluída).
- O código portado do tema é MIT: manter o aviso de copyright e registrar a origem em
  [../../compliance/licensing.md](../../compliance/licensing.md).

## Alternativas consideradas

- Biblioteca de componentes React de terceiros com tema customizado: aproximaria, mas não
  reproduziria o menu lateral, os selos e os tokens; acrescentaria peso e uma camada de tema.
- Framework de CSS utilitário: reescreveria os estilos em outra notação, sem ganho.
