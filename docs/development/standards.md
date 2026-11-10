# Padrões de desenvolvimento

Versão inicial. A tarefa 006 completa com configurações de lint, formatação e exemplos, quando o
workspace existir.

## Código

- Idioma: inglês para identificadores, comentários, logs e chaves de API/configuração
  ([ADR-001](../architecture/decisions/ADR-001-project-identity.md)).
- Rust: `cargo fmt` e `cargo clippy` sem avisos são condição de aceitação. `unsafe` somente em FFI e
  em pontos de desempenho medidos, sempre com comentário `// SAFETY:` explicando a invariante.
- Erros: tipos de erro por módulo, propagados com contexto; sem `unwrap`/`expect` fora de testes e
  de invariantes comprovadas; sem `panic` em caminhos de recepção.
- Caminhos críticos (aquisição, DSP): sem alocação por bloco, sem E/S bloqueante, sem logs por bloco.
- TypeScript: modo estrito, ESLint sem avisos, sem `any` implícito.
- CSS: somente tokens (`var(--token)`); nenhuma cor ou medida crua em componentes
  ([../frontend/design-system.md](../frontend/design-system.md)).
- Comentários explicam o porquê, não o quê. Sem código morto nem trechos comentados.
- Cabeçalho SPDX em arquivos de código, após a definição da licença
  ([ADR-007](../architecture/decisions/ADR-007-project-license.md)).

## Commits

Formato Conventional Commits, em inglês, no imperativo:

```
<tipo>(<escopo>): <resumo com até 72 caracteres>

<corpo opcional: o que mudou e por quê>

Task: NNN
```

- Tipos: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`.
- Escopo: módulo ou área (`sdr-hal`, `dsp`, `api`, `frontend`, `docs`, `tasks`…).
- Um commit trata de um assunto. Refatoração não se mistura com funcionalidade.
- O texto descreve exclusivamente a alteração técnica. Sem referências a ferramentas automatizadas,
  sem linhas de coautoria ou assinaturas geradas por ferramentas (seção 7 do `AGENTS.md`).
- Nunca versionar segredos, arquivos de configuração locais, bancos ou gravações IQ.

## Branches

- `main` é a branch principal e deve permanecer íntegra: nada entra com falha não justificada nos
  testes obrigatórios.
- Trabalho em branch por tarefa: `task/NNN-titulo-curto`. Integração por pull request com a CI
  aprovada, quando o repositório remoto e a CI existirem.

## Dependências

Antes de adicionar uma dependência, avaliar e registrar na tarefa:

1. Licença (compatível com [../compliance/licensing.md](../compliance/licensing.md)).
2. Manutenção (atividade recente, mantenedores).
3. Maturidade (versão estável, adoção).
4. Vulnerabilidades conhecidas.
5. Desempenho e consumo de memória.
6. Compatibilidade com Linux ARM64, Linux x86_64 e Windows x86_64.

Versões fixadas; `Cargo.lock` e `package-lock.json` versionados; atualização em tarefa própria.
Preferir a biblioteca padrão e o que já está no projeto. Biblioteca madura não é reimplementada sem
motivo técnico; biblioteca abandonada não é adotada.

## Refatoração

Antes de refatorar, responder na tarefa:

1. Qual problema concreto será resolvido?
2. Qual o impacto?
3. Existe uma solução menor?
4. Quais módulos serão afetados?
5. Quais testes protegem a alteração?
6. A refatoração é realmente necessária?

Estratégias obrigatórias: alterações localizadas; interfaces estáveis; contratos documentados;
testes de regressão; migrações graduais; *feature flags* quando apropriado; versionamento de
esquemas; revisão de diffs; CI obrigatória.

## Contratos

Mudança em trait pública, API REST/WebSocket, esquema do JSON, esquema do SQLite ou metadados de
plugin exige: levantamento dos consumidores, versão nova quando incompatível, migração e atualização
do documento do contrato na mesma alteração.
