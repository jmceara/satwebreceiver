# Requisitos — configuração JSON

## Arquivo principal

Todas as configurações principais ficam em um arquivo JSON com o nome do projeto:
`satwebreceiver.json` ([ADR-001](../architecture/decisions/ADR-001-project-identity.md)).

## Seções

General, Network, Interface, Security, SDR, Satellites, Antenna, Pipelines, Processing, Storage,
Images, Monitoring, Plugins.

## Interface de configuração

Todas as opções operacionais suportadas são administráveis pela interface web. Implementar:
validação; valores padrão; migração de esquema; backup; restauração; validação antes de salvar;
escrita atômica; recuperação de configurações inválidas.

## Segurança

Senhas e segredos não são armazenados em texto puro no arquivo JSON. Credenciais usam mecanismo
apropriado de armazenamento ([../security/baseline.md](../security/baseline.md)).

## Persistência

- O arquivo JSON é a fonte principal das configurações.
- O SQLite pode armazenar metadados, históricos, estatísticas, índices e informações operacionais.
- O banco de dados não substitui o arquivo de configuração principal.

Decisão: [ADR-006](../architecture/decisions/ADR-006-persistence.md).
