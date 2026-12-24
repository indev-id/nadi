# Monitors

A monitor is one thing nadi watches. Add one with **New monitor**, and press **Test** before you save:
nadi checks it once and shows the answer.

## Kinds

| Kind | It is up when | You enter |
| --- | --- | --- |
| **HTTP** | The address answers with a status you expect | URL |
| **Keyword** | The same, and the page contains your text (or doesn't) | URL and text |
| **JSON** | A value in the answer of an API is what you expect | URL, value and rule |
| **SSL** | The certificate is valid, trusted and made for this address | Host, or `host:port` |
| **Domain** | The name is registered and hasn't expired | Domain name |
| **TCP port** | The port accepts a connection | `host:port` |
| **Ping** | The host answers a ping | Host or IP address |
| **DNS** | The name has a record, or exactly the one you expect | Name |
| **Heartbeat** | Your job called nadi in time | Nothing. nadi gives you an address |

## Settings of every monitor

| Setting | Default | |
| --- | --- | --- |
| Check every | 60 seconds | 30 seconds to 1 day in the dashboard, 10 seconds to 24 hours with the [API](api.md) |
| Timeout | 10 seconds | 1 to 120 seconds. A check that takes longer has failed |
| Alert after | 2 failures in a row | See [below](#when-is-it-down) |
| Group | None | Monitors of a group are listed together, with a summary |
| Ask the second location | On | Only when you have [one](configuration.md#a-second-location) |
| Channels | The default ones | Who is told. See [Notifications](notifications.md) |

## When is it down?

One failed check can be a hiccup of the network. So by default nadi shows the monitor as **degraded**
after the first failure, checks again sooner than usual, and calls it **down** only when that fails too.
Then it alerts you and opens an incident for your team.

It is **up** again after one good check. Choose fewer failures to hear about problems sooner, or more for
a service that is often slow for a moment.

| State | Meaning |
| --- | --- |
| Up | The last check worked |
| Degraded | It failed, but not often enough to be sure |
| Down | It failed as many times in a row as you allow |
| Maintenance | [Planned work](incidents.md#maintenance) is running. Nobody is alerted |
| Paused | You stopped the checks |

## HTTP, keyword and JSON

| Setting | Default | |
| --- | --- | --- |
| Method | `GET` | Also `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`, `OPTIONS` |
| Headers and body | | **Format** tidies JSON. JSON pasted into Headers becomes header lines |
| Healthy status codes | `200-299` | Pick them from the list or type them. Ranges, lists and classes work: `200,204,301` or `2xx,404` |
| Follow redirects | On | |
| User and password | | HTTP basic sign-in |

A keyword can ignore upper and lower case, or be turned around: down when the text **is** there.

### A value in JSON

Many APIs answer `200 OK` even when something behind them is broken. A **JSON** monitor reads one value and compares
it:

```json
{ "status": "ok", "queue": { "waiting": 12 }, "nodes": [{ "ready": true }] }
```

| Value to check | Healthy when it | Expected |
| --- | --- | --- |
| `status` | is | `ok` |
| `queue.waiting` | is less than | `500` |
| `nodes[0].ready` | is | `true` |

Other rules: is not, contains, is more than, is at least, is at most, and is there. The path only leads to a value;
queries and calculations are not supported. nadi reads up to 4 MB of the answer.

## SSL certificates

Every HTTP, keyword and JSON monitor of an `https` address also watches its certificate. When the address
redirects, nadi watches each certificate on the way, so an old one on `example.com` doesn't hide behind the
new one on `www.example.com`.

Add an **SSL** monitor for everything else: mail servers, databases, or a website whose pages you don't want to
request. It uses port 443 unless you add another one. Once an hour is often enough.

| Setting | Default | |
| --- | --- | --- |
| First warning, days before it expires | 14 | And again at 7, 3 and 1. `0` turns it off |
| Accept a certificate that browsers don't trust | Off | For certificates that you signed yourself. nadi still warns before they expire |
| SSL starts | From the port | Only for SSL monitors. Mail servers and PostgreSQL begin in plain text and then switch: SMTP on 25, 587 and 2525, IMAP on 143, POP3 on 110, PostgreSQL on 5432. Choose it yourself for other ports |

The monitor goes **down** when the certificate has expired, belongs to another address, or can't be traced to an
issuer that browsers trust. The last one often means that the server doesn't send the intermediate certificate:
your own browser may know it already and show no problem, while other visitors get a warning.

The page of the monitor shows who issued the certificate, for which names, and until when. The dashboard lists the
ones that expire next.

## Domain names

A **Domain** monitor asks the public registry when the registration ends, once a day. It warns your channels 30
days before, and again at 7, 3 and 1. It goes **down** when the name has expired or nobody owns it.

- Enter the name that you registered, such as `example.com`. A web address or `www.` in front is fine too, but not
  another subdomain like `shop.example.com`.
- Some registries don't publish the date, `.de` and `.eu` among them. nadi says so and can only see whether the name
  is registered.
- When the registry doesn't answer, that is not an outage of your domain. nadi asks again later.

## DNS

Types: `A`, `AAAA`, `CNAME`, `MX`, `TXT`, `NS`, `SOA` and `CAA`. Enter an expected value to notice when a
record is changed. Without a resolver of your own, nadi asks Cloudflare (`1.1.1.1`), so it sees what
the world sees. For names that exist only in your network, enter the address of your own DNS server.

## Heartbeat

For cron jobs, backups and workers: things that nadi can't reach, or that only run now and then. Call the
address of the monitor when the work is done:

```bash
curl -fsS https://status.example.com/api/push/YOUR_TOKEN
```

If no call comes within the interval and its grace time, the monitor goes down. The grace time is half the
interval unless you choose another.

You can add details, with `GET` or `POST`:

| Parameter | |
| --- | --- |
| `status=down` | Something failed. nadi alerts at once |
| `msg` | A short text, shown in nadi and in the alert |
| `ping` | How long it took, in milliseconds, for the chart |

```bash
/opt/backup.sh && S=up || S=down; curl -fsS "https://status.example.com/api/push/YOUR_TOKEN?status=$S&msg=backup"
```

The address needs no sign-in, so treat it like a password.

## Good to know

- **Test** also works for a saved monitor. It doesn't change the state and sends nothing.
- **Pause** stops the checks and the alerts, and keeps the history.
- Single results are kept for 30 days, uptime per day for 400 days. You can change the first one in
  [the settings](configuration.md#settings).
- In Docker, `localhost` is the container itself. Use the name of the other service, in the same Docker
  network, or `host.docker.internal` for the server itself. On Linux, that name needs
  `--add-host host.docker.internal:host-gateway`.
