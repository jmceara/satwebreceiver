# Alertas

Versão em inglês: [alerts.md](alerts.md).

A página **Alertas** lista os alertas que a estação gerou e, abaixo da lista, as regras que os geram. Os alertas apenas
informam: nada nesta página age sobre a estação.

## A lista e o reconhecimento

O alerta mais recente aparece primeiro. Filtre por severidade, fonte, estado (ativo, resolvido, retirado), reconhecimento ou
período em UTC, e abra um alerta para ver o detalhe: a regra, os assuntos (por exemplo o receptor ou o pipeline), o valor que o
gerou e quando foi gerado e resolvido. Um alerta que deixa de ser verdadeiro é marcado como *resolvido* e continua na lista. A
barra superior mostra quantos alertas ativos aguardam reconhecimento e a maior severidade entre eles; ela leva a esta página.
Alertas novos chegam sem recarregar a página.

**Reconhecer** registra seu nome de usuário e a hora. Não silencia a regra nem esconde o alerta, e exige a permissão de reconhecer
alertas. O histórico é mantido pelo período de retenção da estação e tem tamanho limitado.

## Regras

Cada regra observa uma fonte (um receptor perdido, um pipeline em erro, produtos não recebidos etc.) e gera um alerta quando a
condição é verdadeira.

- **Fonte.** Todas as fontes desta versão podem ser escolhidas. Uma fonte que uma versão futura adicione e esta não leia aparece
  como *Not Implemented*: a regra é guardada, mas nunca dispara.
- **Condição.** As condições que a fonte aceita: um estado está em vigor, um evento acontece, um valor está acima ou abaixo de um
  limite, ou nada chegou durante o tempo do limite.
- **Limite.** Na unidade mostrada no campo (por exemplo graus Celsius, porcentagem ou minutos); a faixa aceita aparece abaixo.
- **Duração.** Segundos em que a condição deve se manter antes de o alerta ser gerado; 0 gera na hora.
- **Severidade** e **Ativada.** Uma regra ativada é avaliada; a chave na lista ativa ou desativa a regra imediatamente.

Escolha **Adicionar regra** para criar uma, **Editar** para alterar e **Excluir** para remover (o histórico de alertas é mantido).
A regra vale sem reiniciar a estação. Se um valor for recusado, a mensagem da estação aparece no alto do formulário e nada é
salvo. Se outra pessoa alterou a configuração nesse meio tempo, as regras são lidas de novo e a alteração deve ser refeita.

Alterar regras exige a permissão de alterar a configuração; sem ela, as regras e os ajustes de ruído são mostrados, mas não podem
ser editados.

## Ajustes de ruído

- **Intervalo de repetição.** Minutos entre repetições de um alerta que continua ativo; 0 nunca repete.
- **Janela de agrupamento.** Segundos em que os alertas de uma regra são reunidos em um só; 0 não reúne.
- **Períodos silenciosos.** Janelas diárias, no fuso horário da estação, em que os alertas ficam retidos, nos dias escolhidos; um
  fim anterior ao início termina no dia seguinte. Alertas com severidade igual ou maior que a *menor severidade nos períodos
  silenciosos* passam mesmo assim.

## Canais de entrega

Administradores podem enviar os alertas para fora da estação. Todo canal começa desligado. Esta versão tem quatro: o **webhook**,
que envia cada alerta como mensagem JSON para um endereço seu, como um serviço de automação; o **Telegram**, o **ntfy**
(notificações no celular) e o **e-mail**. Segredos (senhas e tokens) ficam no armazenamento de credenciais, nunca no arquivo de
configuração, nos registros ou nas respostas da interface.

### Webhook

1. Escreva o **Endereço**, escolha a **menor severidade enviada** e escolha **Salvar canal**. Um endereço neste computador ou na
   rede local é recusado, a menos que *Permitir um endereço neste computador ou na rede local* esteja ligado.
2. Se o serviço pedir um token, escreva-o em **Segredo** (por exemplo `Bearer` e o token) e escolha **Salvar segredo**. Ele nunca é
   mostrado de novo; a página só informa se há um definido. Não coloque o token no endereço, que outros usuários podem ler.
3. Escolha **Enviar um alerta de teste**. A mensagem é marcada como teste e a página informa se foi entregue ou por quê não. O
   teste funciona com o canal desligado.
4. Ligue **Enviar alertas pelo webhook** e salve.

Um alerta que não pode ser entregue é tentado até quatro vezes em cerca de seis minutos e depois abandonado; a página mostra a
última falha e quantas houve. Ligue a regra `delivery-failed` para ser avisado também na estação. Os alertas continuam sempre na
lista.

### Telegram

1. No Telegram, converse com o **BotFather**, crie um bot e copie o token. Adicione o bot ao grupo (ou inicie uma conversa com ele)
   e anote o número do chat, ou o `@nome` de um canal público.
2. No cartão **Telegram**, escreva o **Chat**, escolha a menor severidade e escolha **Salvar ajustes do Telegram**.
3. Escreva o **Token do bot** e escolha **Salvar token do bot**. Ele nunca é mostrado de novo.
4. Escolha **Enviar uma mensagem de teste**, depois ligue **Enviar alertas pelo Telegram** e salve.

As mensagens seguem o idioma da interface. Se o Telegram pedir que a estação diminua o ritmo, ela espera o tempo pedido. Um token
recusado ou um chat em que o bot não pode escrever aparece como *The server refused the message*, com o status. O Telegram é
alcançado pela internet, então este canal exige que a estação tenha acesso a ela.

### ntfy

1. Instale o aplicativo ntfy e assine um tópico com um nome que ninguém adivinhe: em um servidor público, qualquer pessoa que
   conheça o tópico pode lê-lo.
2. No cartão **ntfy**, escreva o **Servidor** (por exemplo `https://ntfy.sh`) e o **Tópico**, escolha a menor severidade e escolha
   **Salvar ajustes do ntfy**. Para um servidor na sua rede, ligue também **Permitir um servidor neste computador ou na rede local**.
3. Somente se o tópico exigir login, escreva o **Token de acesso** e escolha **Salvar token de acesso**. Ele nunca é mostrado de novo.
4. Escolha **Enviar uma notificação de teste**, depois ligue **Enviar alertas pelo ntfy** e salve.

A prioridade segue a severidade (informação normal, aviso alta, crítico máxima) e o texto segue o idioma da interface.

### E-mail

1. No cartão **E-mail**, escreva o **Servidor SMTP**, escolha a **Segurança da conexão** e escreva a **Porta** informada pelo seu
   provedor (normalmente TLS com 465, ou STARTTLS com 587).
2. Escreva o **Usuário**, o **Remetente** (um endereço que o servidor aceite desse usuário) e até dez **Destinatários**, separados
   por vírgulas. Todos veem o endereço uns dos outros. Escolha **Salvar ajustes de e-mail**.
3. Escreva a **Senha** e escolha **Salvar senha**. Muitos provedores pedem uma *senha de aplicativo* em vez da senha da conta. Ela
   nunca é mostrada de novo.
4. Escolha **Enviar um e-mail de teste**, confira se chegou (inclusive na caixa de spam), depois ligue **Enviar alertas por e-mail**
   e salve.

Uma conexão sem segurança serve apenas para um servidor de e-mail neste computador ou na sua rede, com **Permitir um servidor neste
computador ou na rede local** ligado e sem usuário. O certificado do servidor deve vir de uma autoridade pública. Se um
destinatário for recusado, ninguém recebe aquela mensagem e a página mostra *The server refused the message* com o código SMTP.

## Comportamento sob carga

Os alertas são avaliados e enviados à parte da recepção: nunca a atrasam nem a interrompem. Toda fila tem limite. Com a estação
sobrecarregada, os alertas seguem a ordem das demais informações operacionais: são enviados mais devagar (uma pausa entre mensagens
em carga alta e outra maior em carga crítica) e, com a fila cheia, as mensagens mais antigas são descartadas e contadas. As
contagens estão nas métricas da estação (`alerts.events_lost`, `alerts.records_lost`, `alerts.deliveries_dropped`); os alertas
continuam na lista. Um teste com uma enxurrada sintética de 20.000 eventos e um canal que falha deixou a perda de amostras, os
estouros de buffer e a taxa de amostras de uma recepção simulada iguais aos de uma execução sem alertas.
