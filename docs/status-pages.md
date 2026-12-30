# Status pages

A public page with the services you choose and their last 90 days. Two more pages in its menu list maintenance and
the incident history, month by month (in UTC) back to the first one. Make as many as you need: one for customers, one
for partners, one for each product.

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
| Let visitors subscribe | On | By email or webhook. Without a [mail server](#subscribers) only by webhook, and nadi warns you about it |
| Button | | Your own button at the top, such as "Contact us". It opens a web address, an email address or a phone number (`tel:`) |
| Logo and color | Yours | From **Settings → Branding**, or its own. Without one, the nadi logo |
| Language | Same as the others | English or Bahasa Indonesia, for the page and the emails to its subscribers. Set it for all pages under **Settings → General**. Your own text is not translated, and the JSON stays in English |
| Link preview | Your logo | The picture that chat apps and social networks show with a link to the page. PNG or JPG, 1200 × 630 |
| Footer | | A line of your own |

Sections open and close. One with several monitors starts closed and sums them up, such as "1 of 4 down", with one bar
for each day of all its monitors together. Point at a day, or tap it, to see how long it was down, and which maintenance
and incidents there were. Visitors can switch between light and dark; until they do, the
page follows their system.

To delete a page, open **⋯** in the list of status pages. Its subscribers are deleted with it. Monitors and incidents stay.

To put it on its own address, such as `status.example.com`, see
[Deployment](deployment.md#a-private-dashboard-and-public-status-pages).

## Subscribers

**By email** they get a link to confirm first, and every email has a link to unsubscribe. You need a mail
server under **Settings → Email**.

**With a webhook**, the address must be public, start with `https://` and answer a test message with a 2xx
status.

They hear when a service of the page breaks or recovers, and about public incidents and maintenance, but
without internal details.

## Search engines

Public pages have a title, a description, a sitemap at `/sitemap.xml` and data that search engines understand. Private
pages, shared links and the dashboard ask not to be listed.

- Set the public address under **Settings → General**. Without a real one, such as `https://status.example.com`, nadi
  leaves out the canonical address, and link previews have no picture.
- Write a **Description** for the page. It's what people read below the title in search results.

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
