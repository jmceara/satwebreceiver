# Alerts

Brazilian Portuguese: [alerts.pt-BR.md](alerts.pt-BR.md).

The **Alerts** page lists the alerts the station raised and, below the list, the rules that raise them. Alerts only
inform: nothing on this page acts on the station.

## The list and the acknowledgment

The most recent alert comes first. Filter by severity, source, state (active, resolved, withdrawn), acknowledgment or a period
in UTC, and open an alert for its detail: the rule, the subjects (for example the receiver or the pipeline), the value that
raised it and when it was raised and resolved. An alert that stops being true is marked *resolved* and stays in the list. The
top bar shows how many active alerts wait for an acknowledgment and the highest severity among them; it links to this page. New
alerts arrive without reloading the page.

**Acknowledge** records your user name and the time. It does not silence the rule or hide the alert, and it needs the permission to
acknowledge alerts. The history is kept for the retention period of the station and is bounded.

## Rules

Each rule watches one source (a receiver lost, a pipeline in error, products not received, and so on) and raises an alert
when its condition holds.

- **Source.** Every source of this version can be chosen. A source a later version adds and this one does not read is listed
  as *Not Implemented*: a rule kept on it is stored but never fires.
- **Condition.** The conditions the source accepts: a state is in effect, an event happens, a value is above or below a
  threshold, or nothing arrived for the time of the threshold.
- **Threshold.** In the unit shown on the field (for example celsius, percent or minutes); the accepted range is shown below it.
- **Duration.** Seconds the condition must hold before the alert is raised; 0 raises it at once.
- **Severity** and **Enabled.** An enabled rule is evaluated; the switch in the list enables or disables it at once.

Choose **Add rule** to create one, **Edit** to change one and **Delete** to remove one (the alert history is kept). A rule
takes effect without restarting the station. If a value is refused, the station's message appears at the top of the form and
nothing is saved. If someone else changed the configuration in the meantime, the rules are read again and the change must
be repeated.

Changing rules needs the permission to change the configuration; without it the rules and noise settings are shown but cannot
be edited.

## Noise settings

- **Repeat interval.** Minutes between repeats of an alert that stays active; 0 never repeats.
- **Grouping window.** Seconds in which the alerts of one rule are joined in one; 0 joins none.
- **Quiet periods.** Daily windows, in the station time zone, in which alerts are held back, on the chosen days; an end earlier
  than the start ends on the next day. Alerts at or above the *least severity during quiet periods* still pass.

## Delivery channels

Administrators can have the alerts sent outside the station. Every channel is off until it is turned on. This version has four: the
**webhook**, which sends each alert as a JSON message to an address of yours, such as an automation service, **Telegram**, described [below](#telegram), **ntfy** push notifications, described [after it](#ntfy), and [**e-mail**](#e-mail).

1. Write the **Address**, choose the **least severity sent**, and choose **Save channel**. An address on this computer or in the
   local network is refused unless *Allow an address on this computer or in the local network* is on.
2. If the service asks for a token, write it in **Secret** (for example `Bearer` and the token) and choose **Save secret**. It is never shown
   again; the page only says whether one is set. Do not put a token in the address, which other users may read.
3. Choose **Send a test alert**. The message is marked as a test, and the page says whether it was delivered or why not. The test
   works while the channel is off.
4. Turn on **Send alerts through the webhook** and save.

An alert that cannot be delivered is tried up to four times in about six minutes and then given up; the page shows the last failure and how many there were. Turn on
the rule `delivery-failed` to be alerted on the station too. The alerts themselves are always in the list. The message format is in
the [technical documentation](../modules/swr-alert.md#webhook-message).

### Telegram

Alerts can arrive as a message in a Telegram chat, sent by a bot that you create.

1. In Telegram, talk to **BotFather**, create a bot and copy its token. Add the bot to the chat (or start a conversation with it) and note the chat number, or the `@name` of a public channel.
2. In the **Telegram** card, write the **Chat**, choose the least severity and choose **Save Telegram settings**.
3. Write the **Bot token** and choose **Save bot token**. It is never shown again; the page only says whether one is set.
4. Choose **Send a test message**, then turn on **Send alerts through Telegram** and save.

The messages are in the language of the interface. If Telegram asks the station to slow down, it waits as long as asked. A refused
token or a chat the bot cannot write to is shown as *The server refused the message*, with the status. Telegram is reached over the
internet, so this channel needs the station to have it.

### ntfy

Alerts can arrive as push notifications on your phone through [ntfy](https://ntfy.sh), on the public server or on one of your own.

1. Install the ntfy app and subscribe to a topic with a name nobody can guess: on a public server anyone who knows the topic can read it.
2. In the **ntfy** card, write the **Server** (for example `https://ntfy.sh`) and the **Topic**, choose the least severity and choose **Save ntfy settings**. For a server in your own network, also turn on **Allow a server on this computer or in the local network**.
3. Only if the topic needs a sign-in, write the **Access token** and choose **Save access token**. It is never shown again; the page only says whether one is set.
4. Choose **Send a test notification**, then turn on **Send alerts through ntfy** and save.

The priority follows the severity (information normal, warning high, critical maximum) and the text is in the language of the interface. A refused token or topic is shown as *The server refused the message*, with the status.

### E-mail

Alerts can arrive as plain-text e-mail through an SMTP server, such as the one of your e-mail provider.

1. In the **E-mail** card, write the **SMTP server**, choose the **Connection security** and write the **Port** your provider tells you (usually TLS with 465, or STARTTLS with 587).
2. Write the **User name**, the **Sender** (an address the server accepts from that user) and up to ten **Recipients**, separated by commas. All of them see each other's address. Choose **Save e-mail settings**.
3. Write the **Password** and choose **Save password**. Many providers ask for an *application password* instead of the one of the account. It is never shown again; the page only says whether one is set.
4. Choose **Send a test e-mail**, check that it arrived (also in the spam folder), then turn on **Send alerts by e-mail** and save.

A connection without security is only for a mail relay on this computer or in your own network, with **Allow a server on this computer or in the local network** turned on and no user name. The certificate of the server must come from a public authority. If one recipient is refused, nobody receives that message and the page shows *The server refused the message* with the SMTP code.

## Behavior under load

Alerts are evaluated and sent apart from the reception: they never slow down or interrupt it. Every queue is bounded. When the
station is overloaded, alerts rank with the other operational information: they are sent more slowly (a pause between messages at
high load and a longer one at critical load), and when a queue is full the oldest messages are dropped and counted. The counts are
in the station metrics (`alerts.events_lost`, `alerts.records_lost`, `alerts.deliveries_dropped`); the alerts themselves stay in the
list. A test with a synthetic flood of 20,000 events and a failing channel left the sample loss, the buffer overruns and the sample
rate of a simulated reception as they were without alerts ([testing](../development/testing.md#alerts-under-load)).
