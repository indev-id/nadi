# Changelog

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
