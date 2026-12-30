# Notifications

Add a channel under **Notifications**, and press **Send test** to see that it arrives. Channels marked as
**default** are chosen for every new monitor. You can pick others for each monitor.

## What you hear about

| Event | When |
| --- | --- |
| `monitor.down`, `monitor.up` | A monitor broke, or works again |
| `monitor.reminder` | It is still broken, and [nobody has reacted](#when-nobody-reacts). Off until you turn it on |
| `monitor.cert_expiring` | An SSL certificate expires soon |
| `monitor.domain_expiring` | A domain name expires soon |
| `incident.created`, `incident.updated`, `incident.resolved` | Someone wrote or updated an [incident](incidents.md) and chose to notify |
| `maintenance.scheduled`, `maintenance.started`, `maintenance.completed` | [Maintenance](incidents.md#maintenance) with **Send notifications** on |

"Down" and "back up" are two messages. The second one says how long it took.

## Mention someone

**Mention on outages** wakes up the right people when something is down, or an incident is critical. Other messages and
**Send test** mention nobody. Separate several with commas.

| Channel | You can enter |
| --- | --- |
| Slack | `@channel`, `@here`, a member ID (`U012AB3CD`) or a group ID (`S0614TZR7`). Copy a member ID from **⋮** in their profile |
| Discord | `@everyone`, `@here`, a user ID, or `&` and a role ID |
| Google Chat | `@all` or a user ID |
| Telegram | Usernames |
| Mattermost, Rocket.Chat | `@channel` or `@all`, `@here`, or usernames |

## Set up a channel

| | Channel | What you need |
| :-: | --- | --- |
| <img src="../web/channels/slack.svg" alt="" width="18"> | Slack | An [incoming webhook](https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/). It can [mention someone](#mention-someone) |
| <img src="../web/channels/discord.svg" alt="" width="18"> | Discord | A [webhook of the channel](https://support.discord.com/hc/en-us/articles/228383668-Intro-to-Webhooks) |
| <img src="../web/channels/teams.svg" alt="" width="18"> | Microsoft Teams | The URL of a workflow that posts to a channel when a webhook request comes in |
| <img src="../web/channels/google_chat.png" alt="" width="18"> | Google Chat | A webhook of the space |
| <img src="../web/channels/telegram.svg" alt="" width="18"> | Telegram | The token of a [bot](https://core.telegram.org/bots/tutorial), and the ID of the chat |
| <img src="../web/channels/mattermost.svg" alt="" width="18"> | Mattermost | An incoming webhook |
| <img src="../web/channels/rocketchat.svg" alt="" width="18"> | Rocket.Chat | An incoming webhook |
| <img src="../web/channels/pagerduty.svg" alt="" width="18"> | PagerDuty | The key of an Events API v2 integration |
| <img src="../web/channels/opsgenie.svg" alt="" width="18"> | Opsgenie | An API key, and your region |
| <img src="../web/channels/ntfy.svg" alt="" width="18"> | ntfy | A topic. Also your own server and a token, if you have them |
| <img src="../web/channels/gotify.svg" alt="" width="18"> | Gotify | Your server and the token of an app |
| <img src="../web/channels/pushover.svg" alt="" width="18"> | Pushover | Your user key and the token of an app |
| <img src="../assets/channels/email.svg" alt="" width="18"> | Email | Addresses, and a mail server under **Settings → Email** |
| <img src="../assets/channels/webhook.svg" alt="" width="18"> | Webhook | [Your own address](#webhook), or [any service with an HTTP API](#write-the-message-yourself) such as WhatsApp or SMS |

PagerDuty and Opsgenie close their alert by themselves when nadi says that it's over. Maintenance and other
news never page anyone.

## When nobody reacts

One message is easy to miss at night. Under **Notifications → When nobody reacts** you can:

- **Repeat the alert** every few minutes, to the channels that got it first.
- **Also alert someone else** after a while, such as a phone when nobody saw the chat. That channel also hears
  when it's over.

Both stop when someone presses **Acknowledge** on the incident, writes an update there, or the monitor recovers.
Paused monitors and those in maintenance stay quiet too. After a day, nadi repeats an alert every six hours at most.

This works for the incidents that nadi opens by itself, so keep **Settings → General → Open incidents
automatically** on. Incidents that people open by hand are not repeated, and visitors of your status page never
get reminders. PagerDuty and Opsgenie see a reminder as the same alert, so they don't open a second one.

## When a message can't be delivered

nadi tries again after 3 seconds, 15 seconds, 1 minute, 3 minutes and 10 minutes. Messages of a channel wait
for each other, so "back up" never arrives before "down". A clear no, such as a wrong key, is not tried again.

A channel that fails is marked in **Notifications** and on the dashboard, and its delivery log shows the
reason. Messages that are still waiting are kept in the database, so they also go out after a restart or a crash.
Only news from more than a day ago is dropped, with a line in the delivery log. In rare cases a message arrives
twice, when nadi stops at the moment it is being sent.

Messages to subscribers of a status page are tried three times. They survive a restart too.

## Webhook

nadi sends a `POST`, or a `PUT` if you prefer, with your own headers if you add some:

```json
{
  "event": "monitor.down",
  "title": "Postgres is down",
  "message": "Connection refused",
  "severity": "critical",
  "url": "https://nadi.internal/monitors/6",
  "monitor": { "id": 6, "name": "Postgres", "kind": "tcp", "target": "10.0.0.9:5432", "group": "Production" },
  "incident": null,
  "maintenance": null,
  "dedup_key": "nadi-monitor-6",
  "timestamp": 1797877873732,
  "source": { "name": "Acme", "app": "nadi", "version": "0.4.0" }
}
```

- `severity` is `critical`, `warning`, `success` or `info`.
- `dedup_key` is the same for "down" and "up" of one monitor, so you can match them.
- `timestamp` is when it happened, in milliseconds.
- The event is also in the header `X-Nadi-Event`.
- Answer with a 2xx status. Redirects are not followed, so enter the final address.

### Write the message yourself

Many services want their own format. Choose **My own JSON**, **My own form fields** or **My own text** as the
message, and put placeholders where the real values go:

```json
{ "text": "{{emoji}} {{title}}\n{{message}}\n{{url}}" }
```

| Placeholder | Example |
| --- | --- |
| `{{title}}`, `{{message}}` | `Postgres is down`, `Connection refused` |
| `{{emoji}}`, `{{severity}}`, `{{event}}` | 🔴, `critical`, `monitor.down` |
| `{{url}}`, `{{site}}` | The link into nadi, and the name of your organization |
| `{{time}}`, `{{timestamp}}` | `Dec 24, 2026 · 03:12 UTC`, and the same in milliseconds |
| `{{dedup_key}}` | `nadi-monitor-6` |
| `{{monitor.name}}`, `.target`, `.group`, `.kind`, `.id` | The monitor, empty for other news |
| `{{incident.title}}`, `.status`, `.severity`, `.id` | The incident, empty for other news |
| `{{maintenance.title}}` | The maintenance, empty for other news |

- nadi escapes the values, so quotes and line breaks in a message can't break your JSON.
- In JSON, keep the quotes around a placeholder: `"{{title}}"`.
- Form fields are one `name=value` per line. Write `\n` for a line break.
- Placeholders also work in the address. With the method `GET`, that is all nadi sends.
- **The answer must contain** is for services that answer "200 OK" even when sending failed. nadi then looks for
  that text in the answer, and tries again when it isn't there.

Some examples, also under **Start from an example** in the form:

| | Address | Message | Extra headers |
| --- | --- | --- | --- |
| WhatsApp with [Fonnte](https://docs.fonnte.com/api-send-message/) | `https://api.fonnte.com/send` | Form fields: `target=0812…` and `message={{title}}\n{{message}}`. The answer must contain `"status": true` | `Authorization: YOUR_TOKEN` |
| SMS with [Twilio](https://www.twilio.com/docs/messaging/api/message-resource) | `https://SID:TOKEN@api.twilio.com/2010-04-01/Accounts/SID/Messages.json` | Form fields: `To=+62…`, `From=+1…` and `Body={{title}}. {{message}}` | |
| [LINE](https://developers.line.biz/en/reference/messaging-api/#send-push-message) | `https://api.line.me/v2/bot/message/push` | JSON: `{ "to": "ID", "messages": [{ "type": "text", "text": "{{title}}" }] }` | `Authorization: Bearer YOUR_TOKEN` |

They follow the documentation of each service. Press **Send test** to see that yours works.

### Check the signature

Set a secret, and every request has `X-Nadi-Timestamp` and `X-Nadi-Signature`. The signature is the
HMAC-SHA256 of the timestamp, a dot and the raw body:

```python
import hashlib, hmac, time

def from_nadi(secret: bytes, headers, body: bytes) -> bool:
    sent = headers["X-Nadi-Timestamp"]
    good = "sha256=" + hmac.new(secret, sent.encode() + b"." + body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(good, headers["X-Nadi-Signature"]) and abs(time.time() - int(sent)) < 300
```

Use the body exactly as it arrived, before you parse it.

## Visitors of your status page

They subscribe on the page, by email or with a webhook, and get a shorter message without addresses, error
details or tags. [More about subscribers](status-pages.md#subscribers)
