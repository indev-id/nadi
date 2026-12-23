# Changelog

## Unreleased

- Import monitors and notification channels from Uptime Kuma, monitors from UptimeRobot and Better Stack, or your
  own list, with a preview of what will be added
- Export monitors, notification channels and status pages to one JSON file, and import it into another nadi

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
- A REST API and an MCP server
- One program for Linux and macOS, a Docker image and an installer
