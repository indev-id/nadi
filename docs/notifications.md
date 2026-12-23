# Notifications

Add a channel under **Notifications**, and press **Send test** to see that it arrives. Channels marked as
**default** are chosen for every new monitor. You can pick others for each monitor.

## What you hear about

| Event | When |
| --- | --- |
| `monitor.down`, `monitor.up` | A monitor broke, or works again |
| `monitor.cert_expiring` | A certificate expires soon |
| `incident.created`, `incident.updated`, `incident.resolved` | Someone wrote or updated an [incident](incidents.md) and chose to notify |
| `maintenance.scheduled`, `maintenance.started`, `maintenance.completed` | [Maintenance](incidents.md#maintenance) with **Send notifications** on |

"Down" and "back up" are two messages. The second one says how long it took.

## Set up a channel

| | Channel | What you need |
| :-: | --- | --- |
| <img src="../web/channels/slack.svg" alt="" width="18"> | Slack | An [incoming webhook](https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/). It can mention someone when something is down: `<!here>`, `<!channel>`, `<@U123>` or a group with `<!subteam^S123>` |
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
| <img src="../assets/channels/webhook.svg" alt="" width="18"> | Webhook | [Your own address](#webhook) |

PagerDuty and Opsgenie close their alert by themselves when nadi says that it's over. Maintenance and other
news never page anyone.

## When a message can't be delivered

nadi tries again after 3 seconds, 15 seconds, 1 minute, 3 minutes and 10 minutes. Messages of a channel wait
for each other, so "back up" never arrives before "down". A clear no, such as a wrong key, is not tried again.

A channel that fails is marked in **Notifications** and on the dashboard, and its delivery log shows the
reason. Messages that are still waiting are lost when nadi restarts.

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
  "source": { "name": "Acme", "app": "nadi", "version": "0.1.0" }
}
```

- `severity` is `critical`, `warning`, `success` or `info`.
- `dedup_key` is the same for "down" and "up" of one monitor, so you can match them.
- `timestamp` is when it happened, in milliseconds.
- The event is also in the header `X-Nadi-Event`.
- Answer with a 2xx status. Redirects are not followed, so enter the final address.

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
