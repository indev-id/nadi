# Status pages

A public page with the services you choose, their last 90 days, open incidents and planned maintenance. Make
as many as you need: one for customers, one for partners, one for each product.

<p align="center">
  <img src="../assets/status-pages.png" alt="Three status pages with different logos and colors." width="820">
</p>

## Make one

Under **Status pages → New status page**, choose a title, an address and the monitors, and sort them into sections.
Visitors see the names of the monitors, never their addresses or errors.

| Setting | Default | |
| --- | --- | --- |
| Public | On | Off: only your team can open it, as a preview |
| Show incidents | On | The public ones |
| Let visitors subscribe | On | By email or webhook |
| Logo and color | Yours | From **Settings → Branding**, or its own |
| Language | Same as the others | English or Bahasa Indonesia, for the page and the emails to its subscribers. Set it for all pages under **Settings → General**. Your own text is not translated, and the JSON stays in English |
| Footer | | A line of your own |

To put it on its own address, such as `status.example.com`, see
[Deployment](deployment.md#a-private-dashboard-and-public-status-pages).

## Subscribers

**By email** they get a link to confirm first, and every email has a link to unsubscribe. You need a mail
server under **Settings → Email**.

**With a webhook**, the address must be public, start with `https://` and answer a test message with a 2xx
status.

They hear when a service of the page breaks or recovers, and about public incidents and maintenance, but
without internal details.

## JSON

Every public page is also JSON, for scripts, other monitoring tools or your own design:

```bash
curl https://status.example.com/api/public/status/acme
```

```json
{
  "page": { "slug": "acme", "title": "Acme", "description": "", "url": "https://status.example.com/status/acme" },
  "status": { "indicator": "operational", "description": "All systems operational" },
  "monitors": [{ "id": 1, "name": "Website", "section": "Website & apps", "status": "up", "latency_ms": 62, "uptime_90d": 99.986, "since": 1794506936575 }],
  "incidents": [],
  "maintenance": [],
  "generated_at": 1798050713916
}
```

| `indicator` | Meaning |
| --- | --- |
| `operational` | Everything works |
| `degraded` | A service has problems, or an incident is open |
| `partial_outage` | Some services are down, or a critical incident is open |
| `major_outage` | Every service is down |
| `maintenance` | Planned work is running |
| `unknown` | There are no recent checks |

Add `?strict=1` and it answers `503` while something is degraded or down. So another tool can watch you with
only the status code. Planned maintenance still answers `200`.

A list of all public pages is at `/api/public/pages`. Times are in milliseconds, answers may be 15 seconds
old, and any website may read them (CORS).

## Share one monitor or incident

**Share** on a monitor or incident makes a secret link to a page without sign-in. Add `.json` to the link of a
monitor to get JSON. Turn sharing off, and the link stops working.

## Badges

A shared monitor also has badges, for a README or a wiki:

```markdown
![Status](https://status.example.com/badge/YOUR_TOKEN/status.svg)
![Uptime](https://status.example.com/badge/YOUR_TOKEN/uptime.svg)
```

The first shows if it's up, the second its uptime of the last 30 days. **Share** on the monitor shows them
ready to copy.
