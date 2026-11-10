# Requisitos — backup, recuperação e retenção

## Implementar

Backup das configurações; backup dos metadados; backup dos históricos importantes; restauração;
verificação de integridade; recuperação de configurações inválidas; recuperação após encerramento
inesperado.

## Fora do backup automático

Arquivos IQ e imagens não entram no backup automático, pois podem ocupar muito espaço.

## Retenção

- Políticas de retenção configuráveis.
- Arquivos recebidos nunca são excluídos sem uma política explícita e configurada.

## Segurança

Arquivo de backup enviado para restauração é entrada não confiável: validar tipo, tamanho, versão de
esquema e conteúdo antes de aplicar ([../security/baseline.md](../security/baseline.md)).
