# Changelog

## Unreleased

- Status pages open faster, most of all when the server is far away: the browser keeps their style and script instead of
  asking for them on every page, and loads a page while the mouse is still on its link
- The switch between light and dark no longer appears a moment after the rest of a status page

## 0.4.0

- A red bar stays at the top of the dashboard while a monitor is down, and the menu counts problems in badges
- Status pages have a menu: **Status**, **Maintenance** and **Incident history**. The last two go month by month
- Status pages without a logo show the one of nadi
- Open incidents show how far along they are, from **Investigating** to **Resolved**, and running maintenance how much
  time is left
- Planned maintenance says when it starts, such as "In 2 days", and how long it takes
- Sections of a status page open and close. Those with several services start closed, summed up in one line
- Visitors can switch a status page between light and dark. It follows their system until they do
- Your own button on a status page, such as "Contact us"
- Sections of a status page and groups of monitors say how many are down, such as "1 of 4 down"
- A clearer card for each day, with the state, the time down, maintenance and incidents
- Status pages are ready for search engines and link previews: description, canonical address, structured data,
  sitemap and a picture of your own
- Delete a status page from the list, not only at the end of its form
- nadi warns when visitors can't subscribe by email because there is no mail server, and when it doesn't know the
  public address of your pages
- **Mention on outages** offers names instead of codes, and works for Slack, Discord, Google Chat, Telegram, Mattermost
  and Rocket.Chat

## 0.3.0

- Hear about it when nadi itself stops: it calls an address of your choice every minute, and the service behind it
  raises the alarm when the calls end
- A second nadi in another place can confirm an outage before you get the alert
- New **Domain** monitor that warns before the registration of a domain name expires
- New **JSON** monitor that checks one value in the answer of an API. JSON queries of Uptime Kuma are imported as such
- Status pages and the emails to their subscribers in Bahasa Indonesia
- Messages to subscribers survive a restart or a crash
- Pick healthy status codes from a list of suggestions, or type your own. A code that means nothing is refused
- Forms say which fields are optional

## 0.2.0

- Alerts that are still waiting survive a restart or a crash, and arrive in order
- Repeat the alert of an outage until someone acknowledges it, and alert a second channel when nobody does. Off
  until you turn it on under **Notifications**
- Write the message of a webhook yourself, as JSON, form fields or text, to reach WhatsApp gateways, SMS, LINE and
  other services. New event: `monitor.reminder`
- Watch the SSL certificate of a mail server, a database or any other port with the new **SSL** monitor
- When an address redirects, watch the certificate of every address on the way
- Say in plain words what is wrong with a certificate, and show who issued it, for which names and until when

## 0.1.0

The first release:

- Monitors for websites and APIs, text on a page, ports, ping, DNS and heartbeats of cron jobs, with warnings
  before a certificate expires
- Messages to Slack, Discord, Microsoft Teams, Google Chat, Telegram, Mattermost, Rocket.Chat, PagerDuty,
  Opsgenie, ntfy, Gotify, Pushover, email and signed webhooks, in order and with retries
- Incidents in Markdown, internal or public, with updates, tags and acknowledgement
- Planned maintenance that pauses the alerts
- Status pages with 90 days of history, their own logo and color, and subscribers by email or webhook
- Public JSON, share links and badges
- A dashboard on a private address and status pages on a public one
- People and teams as Admin, Editor or Viewer, with invites for many at once
- Import monitors and notification channels from Uptime Kuma, monitors from UptimeRobot and Better Stack, or your
  own list, with a preview of what will be added
- Export monitors, notification channels and status pages to one JSON file, and import it into another nadi
- A REST API and an MCP server
- One program for Linux and macOS, a Docker image and an installer
