# REST API

Everything the dashboard does goes over HTTP, so your scripts can do it too. The API is on the address of the
dashboard, and never on the one for [status pages](status-pages.md#json).

## Start

Create a token under **Settings → API and MCP**. It has your role, and you see it only once.

```bash
export NADI=https://nadi.internal NADI_TOKEN=nadi_your_token
```

```bash
curl -H "Authorization: Bearer $NADI_TOKEN" $NADI/api/monitors
```

Send JSON with `Content-Type: application/json`. Times are in Unix milliseconds. An error has a fitting status
and a reason: `{"error": "Title is required"}`.

## Examples

Add a monitor:

```bash
curl -H "Authorization: Bearer $NADI_TOKEN" -H "Content-Type: application/json" $NADI/api/monitors \
  -d '{"name": "API", "kind": "http", "target": "https://api.example.com/health", "interval_s": 30}'
```

Write a public incident:

```bash
curl -H "Authorization: Bearer $NADI_TOKEN" -H "Content-Type: application/json" $NADI/api/incidents \
  -d '{"title": "Checkout is slow", "severity": "minor", "visibility": "public", "monitor_ids": [1], "body": "We are looking into it."}'
```

Say that it's solved:

```bash
curl -H "Authorization: Bearer $NADI_TOKEN" -H "Content-Type: application/json" $NADI/api/incidents/1/updates \
  -d '{"status": "resolved", "body": "Fixed."}'
```

Plan maintenance, for example from your deployment:

```bash
curl -H "Authorization: Bearer $NADI_TOKEN" -H "Content-Type: application/json" $NADI/api/maintenance \
  -d '{"title": "Database upgrade", "starts_at": "2027-01-15T22:00:00Z", "ends_at": "2027-01-15T23:00:00Z", "monitor_ids": [1]}'
```

## Monitors

| | |
| --- | --- |
| `GET /api/monitors` | All of them, with their state |
| `POST /api/monitors` | Add one |
| `GET`, `PUT`, `DELETE /api/monitors/{id}` | Read, change, delete |
| `POST /api/monitors/{id}/pause`, `/resume` | Stop and start the checks |
| `GET /api/monitors/{id}/heartbeats?hours=24&points=240` | Response times for a chart |
| `POST /api/monitors/{id}/share` | `{"enabled": true}` makes a link |
| `POST /api/monitors/test` | Check once, without saving |

| Field | |
| --- | --- |
| `name`, `target` | Text. `target` is a URL, `host:port`, host or name |
| `kind` | `http`, `keyword`, `json`, `tls`, `domain`, `tcp`, `ping`, `dns` or `push` |
| `interval_s`, `timeout_s` | Seconds: 10 to 86400, and 1 to 120 |
| `retries` | Failures to allow before it's down: 0 to 10 |
| `group_name` | A new name makes a new group |
| `channel_ids` | Who is told. Left out, a new monitor gets the default channels |
| `config` | What belongs to the kind, below |

| Kind | `config` |
| --- | --- |
| `http` | `method`, `headers`, `body`, `expected_status`, `follow_redirects`, `ignore_tls`, `auth_user`, `auth_pass`, `cert_expiry_days` |
| `keyword` | The same, and `keyword`, `keyword_case_insensitive`, `keyword_invert` |
| `json` | The same as `http`, and `json_path`, `json_rule` (`equals`, `not_equals`, `contains`, `greater`, `at_least`, `less`, `at_most`, `exists`), `json_value` |
| `domain` | `domain_expiry_days`. `interval_s` is at least 3600 |
| `tls` | `starttls` (`auto`, `none`, `smtp`, `imap`, `pop3`, `postgres`), `ignore_tls`, `cert_expiry_days` |
| `dns` | `record_type`, `resolver`, `expected` |
| `push` | `grace_s` |

All kinds that connect to something also take `"second_location": "never"`.

## Incidents

| | |
| --- | --- |
| `GET /api/incidents` | Filter with `status` (`open`, `resolved`, `all`), `q`, `tag` (several with commas), `from`, `to` and `limit` |
| `POST /api/incidents` | Report one |
| `GET`, `PUT`, `DELETE /api/incidents/{id}` | Read, change, delete |
| `POST /api/incidents/{id}/updates` | `status` and `body` |
| `POST /api/incidents/{id}/ack` | Acknowledge |
| `POST /api/incidents/{id}/share` | `{"enabled": true}` makes a link |

| Field | Default | |
| --- | --- | --- |
| `title`, `body` | | `body` is Markdown |
| `status` | `investigating` | Or `identified`, `monitoring`, `resolved` |
| `severity` | `major` | Or `minor`, `critical` |
| `visibility` | `internal` | Or `public` |
| `monitor_ids` | | None means every status page |
| `tags` | | Only for your team |
| `notify` | `true` | Tell channels and subscribers |

## Maintenance

| | |
| --- | --- |
| `GET`, `POST /api/maintenance` | List, plan |
| `PUT`, `DELETE /api/maintenance/{id}` | Change, delete |
| `POST /api/maintenance/{id}/end` | End it now |

`title`, `starts_at`, `ends_at` and at least one of `monitor_ids` are needed. `description` and `notify` are
optional. The two times can be milliseconds or text like `2027-01-15T22:00:00Z`.

## Import and export

| | |
| --- | --- |
| `GET /api/export` | Monitors and status pages. `?secrets=true` adds passwords, tokens and channels |
| `POST /api/import` | Add what is in a [file](import-export.md) |

| Field | |
| --- | --- |
| `data` | The file |
| `dry_run` | `true` answers with what would happen, row by row, and changes nothing |
| `paused` | `true` adds the monitors without starting them |
| `only` | Which rows of the preview to add: `{"monitors": [0, 2], "channels": [], "pages": []}`. Left out, all of them |

```bash
curl https://nadi.example.com/api/export?secrets=true -H "Authorization: Bearer $NADI_TOKEN" > nadi.json
jq '{data: .}' nadi.json | curl https://other.example.com/api/import -H "Authorization: Bearer $OTHER_TOKEN" -H "Content-Type: application/json" -d @-
```

## Everything else

| | |
| --- | --- |
| `/api/dashboard`, `/api/counts` | The numbers of the dashboard |
| `/api/channels` | Channels. `/{id}/test` sends a test, `/{id}/log` lists what was sent |
| `PUT /api/channels/reminders` | [When nobody reacts](notifications.md#when-nobody-reacts): `remind_every_min`, `escalate_after_min` (0 is off) and `escalate_channels` |
| `/api/pages` | Status pages. `/{id}/subscribers` lists who subscribed |
| `/api/users`, `/api/teams`, `/api/invites` | People, for Admins |
| `/api/settings`, `/api/brand` | Settings, for Admins |
| `POST`, `DELETE /api/settings/location-key` | Make or remove the key with which another nadi can check from here |
| `/api/events` | What changes, as it happens (server-sent events) |

These follow the same pattern: `GET` and `POST` on the list, `PUT` and `DELETE` with an ID. To see the exact
fields, open the developer tools of your browser while you use the dashboard.

Passwords and keys are never sent back. While nadi is at 0.x, fields can still change. Changes are in the
[changelog](../CHANGELOG.md).
