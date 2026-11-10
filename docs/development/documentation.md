# Regras de documentação

## Estrutura

- A documentação é hierárquica: [../INDEX.md](../INDEX.md) → `INDEX.md` da seção → documento.
- Um assunto tem um único documento. Os demais apontam para ele; não repetem.
- Proibido concentrar a documentação em um único arquivo. Documento que passa de cerca de 200 linhas
  ou trata de dois assuntos deve ser dividido.
- A estrutura pode evoluir: seção nova entra no índice geral; documento novo, no índice da seção.

## Índices

Cada `INDEX.md` contém, de forma curta: descrição da seção; lista dos documentos; finalidade de cada
um; quando consultar; relações com outras seções. Índice não contém conteúdo técnico.

Documento planejado e ainda inexistente aparece no índice como "Planejado", com a tarefa ou fase que
o cria. Não criar arquivos vazios.

## Escrita

- Português do Brasil; nomes de arquivo em inglês, minúsculos, com hífens.
- Direta e verificável: o que é, como funciona, onde está. Sem histórico de como se chegou lá (isso
  fica nas ADRs e nos commits).
- Links relativos entre documentos. Referência a código por caminho do arquivo.
- Informação externa sujeita a mudança (frequências, estado operacional de satélites, licenças) leva
  a fonte e a data de verificação.
- Estimativas e dados demonstrativos são identificados como tais.
- Identidade neutra: sem referências a ferramentas automatizadas ou agentes de desenvolvimento.

## Quando documentar

Toda implementação ou alteração atualiza, na mesma tarefa: o documento do módulo (`docs/modules/`),
o contrato afetado, o guia do usuário quando algo visível ao operador mudar, e os índices.

## Documentação de usuário

Em `docs/user-guide/`, escrita para quem não programa. Deve cobrir: instalação, primeiro acesso,
configuração inicial, conexão do SDR, configuração da frequência, ativação do Bias-T, configuração
de satélites, apontamento da antena, recepção, visualização e processamento de imagens,
administração e solução de problemas.

## Consulta

Antes de implementar: `AGENTS.md` → `tasks/INDEX.md` → `docs/INDEX.md` → documentos relevantes.
Abrir somente o necessário. Sem buscas globais sem justificativa técnica.
