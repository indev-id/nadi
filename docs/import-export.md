# Import and export

Both are in **Settings, Import and export**, for Editors and Admins.

## Import

1. Get a JSON file from your old tool, as described below.
2. Choose it, or drop it on the page. nadi shows what it found, and nothing has changed yet.
3. Untick what you don't want, then choose **Import**.

An import only adds. A monitor with the same name, kind and address, a channel with the same name and settings,
and a status page with the same address stay as they are, so importing a file twice does no harm.

To compare first, turn on **Add monitors paused**, or let both tools run for a while. History doesn't move:
uptime starts counting from the first check of nadi.

### Uptime Kuma 2

Version 2 has no backup button, so this reads its database. Run it where Uptime Kuma runs in Docker. It changes
nothing there.

```bash
docker exec uptime-kuma sqlite3 -readonly /app/data/kuma.db "SELECT json_object('monitorList',(SELECT json_group_array(json_object('id',id,'name',name,'type',type,'active',active,'parent',parent,'url',url,'method',method,'hostname',hostname,'port',port,'interval',interval,'timeout',timeout,'maxretries',maxretries,'keyword',keyword,'invert_keyword',invert_keyword,'ignore_tls',ignore_tls,'upside_down',upside_down,'maxredirects',maxredirects,'accepted_statuscodes_json',accepted_statuscodes_json,'json_path',json_path,'json_path_operator',json_path_operator,'expected_value',expected_value,'dns_resolve_type',dns_resolve_type,'dns_resolve_server',dns_resolve_server,'push_token',push_token,'headers',headers,'body',body,'http_body_encoding',http_body_encoding,'auth_method',auth_method,'basic_auth_user',basic_auth_user,'basic_auth_pass',basic_auth_pass,'proxy_id',proxy_id,'conditions',conditions)) FROM monitor),'notificationList',(SELECT json_group_array(json_object('id',id,'name',name,'active',active,'is_default',is_default,'config',config)) FROM notification),'monitorNotification',(SELECT json_group_array(json_object('monitor_id',monitor_id,'notification_id',notification_id)) FROM monitor_notification))" > uptime-kuma.json
```

It works when Uptime Kuma keeps its data in SQLite, not in MariaDB. If your container has another name, change
`uptime-kuma` after `docker exec`.

### Uptime Kuma 1

Open **Settings, Backup** and choose **Export**.

### UptimeRobot

Create a read-only API key under **Integrations & API**.

```bash
curl "https://api.uptimerobot.com/v3/monitors?limit=200" -H "Authorization: Bearer YOUR_API_KEY" > uptimerobot.json
```

With more than 200 monitors, get the next part from the address in `nextLink` and import that file too. Answers of the
older `v2/getMonitors` work as well.

### Better Stack

Create an API token in the settings of your team.

```bash
curl "https://incidents.betterstack.com/api/v6/monitors?per_page=250" -H "Authorization: Bearer YOUR_API_TOKEN" > better-stack.json
```

With more than 250 monitors, add `&page=2` for the next part.

### Your own list

Only an address is required. The fields are those of the [API](api.md#monitors), and the shorter names here work too.

```json
[
  { "name": "Website", "url": "https://example.com" },
  { "name": "Database", "type": "tcp", "url": "db.example.com:5432", "group": "Production", "interval": 30 },
  { "name": "Mail certificate", "type": "ssl", "url": "mail.example.com:465" },
  { "name": "Nightly backup", "type": "heartbeat", "interval": 86400 }
]
```

### What moves

| | |
| --- | --- |
| **Uptime Kuma** | HTTP, keyword, port, ping, DNS and push monitors, with their groups, sign-in, headers and body, and which channels they use. JSON queries that lead to one value become JSON monitors. Other JSON queries and browser monitors become plain HTTP checks |
| **Channels of Uptime Kuma** | Slack, Discord, Teams, Google Chat, Mattermost, Rocket.Chat, Telegram, PagerDuty, Opsgenie, ntfy, Gotify, Pushover, webhooks and email |
| **UptimeRobot** | HTTP, keyword, ping, port and heartbeat monitors. They get your default channels |
| **Better Stack** | Status, keyword, ping and TCP monitors. Mail servers become port checks. They get your default channels |

nadi doesn't guess. A monitor it can't check in the same way, such as a Redis query, a game server or one that is
"upside down", is listed with the reason and left out. A smaller difference is noted next to the monitor.

Worth knowing:

- **Heartbeats of Uptime Kuma keep their token**, and nadi understands the same calls. Point the old host name at
  nadi, or change only the host name in your jobs.
- **Webhooks get other JSON.** Whatever receives them has to read [nadi's format](notifications.md#webhook).
- **Email goes through nadi's own mail server.** Set it up in **Settings, Email**.
- Tags, descriptions, proxies, status pages and history of other tools are not imported.

## Export

**Download** gives you one file with all monitors, channels and status pages.

- **With passwords and notification channels**, the file is all that another nadi needs. Anyone who has it can read them,
  so keep it as safe as a password.
- **Without**, it has no sign-ins, headers, bodies, heartbeat tokens or channels, and you can show it to others.

Uploaded logos, incidents, maintenance, history, people and settings are not in it. To move or save everything, copy
the database: see [Back up](deployment.md#back-up).
