# ADR-006 — Persistência: JSON, SQLite e arquivos

- **Estado:** Aceita
- **Data:** 2026-11-10

## Contexto

O operador precisa de uma configuração legível, portátil e recuperável. O sistema também acumula
metadados, históricos e índices consultáveis, além de arquivos grandes (imagens, LRIT/HRIT, IQ).

## Decisão

- **`satwebreceiver.json`** é a fonte principal de todas as configurações. Tem número de versão de
  esquema, valores padrão, validação antes de salvar, migração entre versões, escrita atômica
  (arquivo temporário + renomeação), backup e recuperação de arquivo inválido.
- **SQLite** guarda metadados, históricos, estatísticas, índices e informações operacionais. Não
  substitui o arquivo de configuração. Esquema versionado por migrações.
- **Arquivos independentes** para imagens, produtos recebidos, arquivos LRIT/HRIT e gravações IQ. O
  banco referencia; não armazena o conteúdo.
- **Segredos fora do JSON.** Senhas e segredos não ficam em texto puro no arquivo de configuração;
  credenciais usam armazenamento próprio com hash e permissões restritas
  ([../../security/baseline.md](../../security/baseline.md)).
- Originais recebidos nunca são modificados; operações de melhoria geram derivados com os parâmetros
  registrados. Nada recebido é excluído sem política de retenção explícita e configurada.

## Consequências

- O banco pode ser reconstruído a partir dos arquivos em caso de perda (reindexação), exceto
  históricos operacionais — por isso entram no backup.
- Backup de configuração e metadados é pequeno; IQ e imagens ficam fora do backup automático.

## Alternativas consideradas

- Configuração no banco: dificulta edição, inspeção, cópia e recuperação manual.
- Apenas arquivos, sem banco: consultas de galeria e histórico ficariam lentas em hardware limitado.
