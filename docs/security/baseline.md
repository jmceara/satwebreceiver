# Linha de base de segurança

Controles que valem desde o primeiro lote de código. A Fase 12 aprofunda; não os inaugura. Versão
inicial: a tarefa 008 acrescenta o modelo de ameaças e os documentos de hardening.

## Rede

- Configuração inicial escuta apenas em endereço local (`127.0.0.1`).
- Acesso remoto exige configuração explícita do operador e autenticação ativa. O sistema não inicia
  exposto em rede sem autenticação configurada.
- Suporte a HTTPS e a mecanismos seguros de acesso remoto (proxy reverso, VPN, túnel) é previsto.
- Nenhuma interface administrativa fica exposta sem proteção.

## API REST

- Validação de todas as entradas, com tipos e limites explícitos.
- Autenticação e autorização em todos os endpoints, exceto os estritamente públicos e documentados.
- Limites de tamanho de requisição e de taxa (*rate limiting*).
- Erros retornam mensagem segura, sem detalhes internos; o detalhe vai para o log.
- Sessões gerenciadas com segurança (expiração, invalidação ao sair, cookies com atributos seguros).

## WebSocket

Autenticação e autorização na conexão; validação de mensagens; limite de tamanho de mensagem; limite
de conexões; tratamento de desconexão; proteção contra abuso; fila limitada por cliente.

## Arquivos e comandos

- Proteção contra *path traversal*: todo caminho vindo de fora é normalizado e confinado aos
  diretórios de dados configurados.
- Proteção contra injeção de comandos: a aplicação não monta comandos de shell com dados externos.
- Arquivos recebidos e enviados (restauração de backup, importação de IQ) são validados em tipo,
  tamanho e conteúdo antes do uso.
- Dados vindos do ar são entrada não confiável: analisadores de pacotes e de arquivos LRIT/HRIT
  validam tamanhos e limites, e são alvo de *fuzz*.

## Segredos e credenciais

- Senhas e segredos nunca em texto puro no `satwebreceiver.json`, no repositório ou em logs.
- Senhas armazenadas somente como hash com algoritmo próprio para senhas; armazenamento de
  credenciais separado, com permissões restritas.
- Logs não registram senhas, tokens ou informações sensíveis.

## Operação

- Permissões mínimas: o serviço não roda como administrador; acesso ao SDR por regra de permissão do
  dispositivo.
- Arquivos de configuração e de credenciais com permissões restritas.
- Limites de recursos: filas, conexões, tamanho de logs e uso de disco são limitados.
- Backups e recuperação após falhas ([../requirements/backup.md](../requirements/backup.md)).
- Arquivos recebidos nunca são excluídos sem política de retenção explícita e configurada.

## Dependências

Auditoria automática (`cargo audit`, `cargo deny`, auditoria de pacotes do frontend) na CI;
vulnerabilidades conhecidas são verificadas; bibliotecas abandonadas são evitadas; atualizações são
controladas.

## Regra de alteração

Configurações de segurança não são modificadas sem justificativa registrada na tarefa. Relaxar um
controle desta página exige ADR.
