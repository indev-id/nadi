<p align="center">
  <a href="https://github.com/indev-id/nadi"><img src="assets/brand/banner.png" alt="nadi by Indev. Know it's down before your users do. From Developer to Developer." width="100%"></a>
</p>

# nadi

<p>
  <a href="https://github.com/indev-id/nadi/actions/workflows/ci.yml"><img src="https://github.com/indev-id/nadi/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/indev-id/nadi/releases"><img src="https://img.shields.io/github/v/release/indev-id/nadi?label=release" alt="Release"></a>
  <a href="https://hub.docker.com/r/indevid/nadi"><img src="https://img.shields.io/docker/pulls/indevid/nadi?label=docker%20pulls" alt="Docker pulls"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/built%20with-rust-93450a?logo=rust&logoColor=white" alt="Built with Rust"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/contributions-welcome-brightgreen" alt="Contributions welcome"></a>
</p>

**Know it's down before your users do.**

*Nadi* is Indonesian for "pulse". It checks your websites, APIs, servers and cron jobs, tells your team
the moment something breaks, and keeps your users informed on a status page.

<p align="center">
  <img src="assets/how-it-works.gif" alt="nadi in five steps. 1: seven monitors are up. 2: Checkout turns red. 3: Slack shows 'Checkout is down, HTTP 503'. 4: the public status page says 'Partial outage: 1 of 6 services down'. 5: Checkout is back up, and Slack says it recovered after 20 seconds." width="820">
</p>

<p align="center"><sub>The real app during a real outage of a test server. The waiting is cut, and the Slack message is drawn with its real text.</sub></p>

- **One command to install**, and four short steps to set up. No database to run, nothing else to install
- **Light**: one program of 11 MB. 100 monitors, checked every 10 seconds, take about 16 MB of memory
- **Fewer false alarms**: a failure is checked again before anyone is woken up
- **Alerts that arrive**: 14 kinds of channels, always in order, and tried again when Slack itself is down, even
  after a restart
- **Someone reacts**: nadi can repeat an alert until it is acknowledged, and then alert someone else
- **Any other service**: write the message yourself, for WhatsApp, SMS, LINE or whatever has an HTTP API
- **Easy to move to**: [bring your monitors](#move-here) from Uptime Kuma, UptimeRobot or Better Stack
- **Private by design**: the dashboard can stay on your own network while the status page is public
- **Yours**: your logo, your color, your server

## How it works

1. **Check.** Every monitor runs on its own schedule.
2. **Confirm.** One failure can be bad luck, so nadi looks again before it calls it an outage. A second nadi in
   another place can confirm it too.
3. **Tell.** Your channels get the alert, and nadi opens an incident for your team.
4. **Inform.** The status page changes by itself. Add your own words when you're ready.
5. **Recover.** When it works again, nadi says so, with how long it was down, and closes that incident.

## What it watches

| | |
| --- | --- |
| **Websites and APIs** | Any HTTP request with headers, body and sign-in |
| **SSL certificates** | Of websites, redirects, mail servers and any other port. Warns before they expire |
| **Domain names** | Warns before the registration expires |
| **Values in JSON** | An API must say `"status": "ok"`, or a queue must stay below 500 |
| **Text on a page** | A page must contain a text, or must not |
| **Ports** | Databases, caches, mail servers and everything else that listens on TCP |
| **Hosts** | Ping |
| **DNS** | A, AAAA, CNAME, MX, TXT, NS, SOA and CAA, also against the answer you expect |
| **Cron jobs and workers** | They call nadi. When they stop calling, you hear about it |

[All options of each kind](docs/monitors.md)

## Install

### With one command

Linux and macOS ([read the script](install.sh)). The same command updates nadi:

```bash
curl -fsSL https://raw.githubusercontent.com/indev-id/nadi/main/install.sh | sh
```

It checks the download, starts nadi, keeps it running after a reboot, and prints a link. Open the link
and follow four short steps: your account, where alerts go, your first monitor, and your team.

> [!IMPORTANT]
> **Set it up right away.** The first person to open a new nadi creates the admin account.

### With Docker

```bash
docker run -d --name nadi --restart unless-stopped -p 3001:3001 -v nadi:/data indevid/nadi
```

Then open `http://localhost:3001`, or the address of your server. There is also a
[docker-compose.yml](deploy/docker-compose.yml) that keeps the dashboard private.

### Let an AI do it

Give this to Claude Code or another assistant that can run commands on your server:

```text
Read https://raw.githubusercontent.com/indev-id/nadi/main/docs/ai-guide.md and set up nadi on this
server. Show me every command that changes something before you run it. Never ask me to paste a
password or webhook here: tell me where to enter it myself.
```

[What it is told](docs/ai-guide.md), so you can check it first.

### From source

With [Rust](https://rustup.rs):

```bash
cargo install --locked --git https://github.com/indev-id/nadi
```

Then start it with `nadi`. [More about running it](docs/deployment.md)

## Move here?

Already using another tool? Bring your monitors with you:

| From | What comes along |
| --- | --- |
| **Uptime Kuma** 1 and 2 | Monitors, groups and notification channels. Cron jobs keep their token |
| **UptimeRobot** | Monitors |
| **Better Stack** | Monitors |
| **Something else** | Whatever you put in a simple JSON list |

1. [Get the file](docs/import-export.md#import) from your old tool.
2. In nadi, open **Settings → Import and export** and choose it.
3. See what will be added, and what nadi can't check in the same way. Untick what you don't want, and import.

Not sure yet? Add everything paused, or let both run side by side for a while. And you're never locked in:
[export](docs/import-export.md#export) your monitors, channels and status pages to one JSON file whenever you want.

## Your dashboard

What needs you comes first, and everything that is fine stays quiet.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="assets/dashboard-light.png">
    <img src="assets/dashboard-dark.png" alt="The dashboard: 7 monitors are down and 3 degraded, with a red bar at the top. Below: uptime, response time, what needs attention and the open incidents." width="820">
  </picture>
</p>

## Tell people what is going on

Write an incident in Markdown, keep it internal or make it public, and post updates until it is solved.
Everyone who subscribed to your status page hears about it. [See it work](docs/incidents.md)

Planned work? Schedule [maintenance](docs/incidents.md#maintenance): it shows on the status page, and
nobody is alerted while it runs.

## Status pages that look like you

As many as you want, each with its own logo and color, in light and dark.

<p align="center">
  <img src="assets/status-pages.png" alt="Three status pages with different logos and colors: Aurora Cloud, all systems operational. Kopi Senja, in Indonesian, working on an incident. Harbor Lines, under maintenance." width="820">
</p>

Every page is also [JSON](docs/status-pages.md#json), so others can monitor you. Single monitors and
incidents can be [shared with a link](docs/status-pages.md#share-one-monitor-or-incident), and there are
[badges](docs/status-pages.md#badges) for your README.

## Where it can notify you

<img src="web/channels/slack.svg" alt="" width="18" height="18" align="texttop"> Slack &nbsp;
<img src="web/channels/discord.svg" alt="" width="18" height="18" align="texttop"> Discord &nbsp;
<img src="web/channels/teams.svg" alt="" width="18" height="18" align="texttop"> Microsoft Teams &nbsp;
<img src="web/channels/google_chat.png" alt="" width="18" height="18" align="texttop"> Google Chat &nbsp;
<img src="web/channels/telegram.svg" alt="" width="18" height="18" align="texttop"> Telegram &nbsp;
<img src="web/channels/mattermost.svg" alt="" width="18" height="18" align="texttop"> Mattermost &nbsp;
<img src="web/channels/rocketchat.svg" alt="" width="18" height="18" align="texttop"> Rocket.Chat &nbsp;
<img src="web/channels/pagerduty.svg" alt="" width="18" height="18" align="texttop"> PagerDuty &nbsp;
<img src="web/channels/opsgenie.svg" alt="" width="18" height="18" align="texttop"> Opsgenie &nbsp;
<img src="web/channels/ntfy.svg" alt="" width="18" height="18" align="texttop"> ntfy &nbsp;
<img src="web/channels/gotify.svg" alt="" width="18" height="18" align="texttop"> Gotify &nbsp;
<img src="web/channels/pushover.svg" alt="" width="18" height="18" align="texttop"> Pushover &nbsp;
<img src="assets/channels/email.svg" alt="" width="18" height="18" align="texttop"> Email &nbsp;
<img src="assets/channels/webhook.svg" alt="" width="18" height="18" align="texttop"> [Signed webhooks](docs/notifications.md#webhook)

Choose the channels for each monitor. [How to set up each one](docs/notifications.md)

## Keep the dashboard private

Give the status pages their own port, and open only that one to the internet:

```bash
nadi --listen 10.0.0.5:3001 --public-listen 0.0.0.0:3002
```

The public port has no sign-in, no API and no settings. Those addresses don't exist there, so a mistake
in your proxy can't open them. [Step by step, with Docker or a proxy](docs/deployment.md#a-private-dashboard-and-public-status-pages)

## Ask your AI assistant

nadi has a built-in [MCP](https://modelcontextprotocol.io) server. Connect it, then ask "what is down
right now?" or "schedule maintenance for the database tonight at ten":

```bash
claude mcp add --transport http nadi https://nadi.internal/mcp --header "Authorization: Bearer nadi_your_token"
```

A token has the role of the person who made it, so a Viewer's assistant can only look.
[All tools](docs/mcp.md). For scripts, there is a [REST API](docs/api.md).

<details>
<summary><b>Watch a cron job</b> with one line</summary>

<br>

Create a **Heartbeat** monitor, then call its address at the end of the job:

```bash
0 2 * * * /opt/backup.sh && curl -fsS https://status.example.com/api/push/YOUR_TOKEN
```

If the call doesn't come in time, nadi alerts you. [More about heartbeats](docs/monitors.md#heartbeat)

</details>

<details>
<summary><b>Who may do what</b></summary>

<br>

| | Viewer | Editor | Admin |
| --- | :-: | :-: | :-: |
| See monitors, incidents and status pages | ✓ | ✓ | ✓ |
| Change them, and maintenance and channels | | ✓ | ✓ |
| Invite people, and change teams, settings and branding | | | ✓ |

Invite many people at once with links. Each person chooses their own password.
[Teams and roles](docs/configuration.md#people-and-roles)

</details>

<details>
<summary><b>Forgot your password?</b></summary>

<br>

An Admin can set a new one under **Settings → Team**. If you run the server:

```bash
docker exec nadi /nadi reset-password you@example.com
```

[Without Docker](docs/configuration.md#a-forgotten-password)

</details>

## Is it right for you?

**Yes, if** you want to know when your sites and services break, tell your users about it, and not take
care of yet another big system for that.

nadi looks from one place: the server it runs on. If that server goes down, so does nadi, so don't put
it next to what it watches, and let something else [watch nadi](docs/deployment.md#watch-nadi).

For some jobs, another tool fits better, alone or next to nadi:

| You need | Use |
| --- | --- |
| Many more kinds of monitors and notification services | [Uptime Kuma](https://github.com/louislam/uptime-kuma) |
| All monitors in a file, in Git | [Gatus](https://github.com/TwiN/gatus) |
| Metrics such as CPU, memory and your own numbers | [Prometheus](https://prometheus.io) and [Grafana](https://grafana.com) |
| Checks from many countries at once | A hosted service |

nadi is at 0.x: it works and is [tested against a real server](CONTRIBUTING.md#check-your-change), but
details can still [change](CHANGELOG.md).

## Read more

[Monitors](docs/monitors.md) ·
[Notifications](docs/notifications.md) ·
[Incidents and maintenance](docs/incidents.md) ·
[Status pages](docs/status-pages.md) ·
[Import and export](docs/import-export.md) ·
[Configuration](docs/configuration.md) ·
[Deployment](docs/deployment.md) ·
[API](docs/api.md) ·
[MCP](docs/mcp.md) ·
[Security](docs/security.md) ·
[Let an AI set it up](docs/ai-guide.md)

## Join in

Have a question? [Ask it here](https://github.com/indev-id/nadi/discussions). Found a bug, or miss a channel?
[Open an issue](https://github.com/indev-id/nadi/issues/new/choose). Want to help? Start with
[Contributing](CONTRIBUTING.md). Found a security problem? [Report it privately](SECURITY.md). And if nadi is
useful to you, a star helps others find it.

nadi is free software under the [MIT license](LICENSE). The channel logos belong to their owners and only
show which service is meant. The Gotify logo is by the [Gotify project](https://github.com/gotify/logo),
CC BY 4.0.

## Made by Indev

<a href="https://indev.id/en"><img src="assets/brand/indev-mark.svg" alt="Indev" width="40"></a>

Made by [Indev](https://indev.id/en), a digital product studio in Indonesia.
From Developer to Developer. Also try [Pulih](https://github.com/indev-id/pulih), which backs up your
databases and brings them back, [Ronda](https://github.com/indev-id/ronda), which tells you which
vulnerabilities your software has, and [awas](https://github.com/indev-id/awas), which tells you when
your server is attacked.
