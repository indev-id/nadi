# Configuration

nadi needs no configuration file. A few things are set when it starts, everything else in the dashboard.

## When it starts

| Flag | Environment | Default | |
| --- | --- | --- | --- |
| `--listen` | `NADI_LISTEN` | `0.0.0.0:3001` | Address of the dashboard, API and MCP |
| `--public-listen` | `NADI_PUBLIC_LISTEN` | | A second address, only for [status pages](deployment.md#a-private-dashboard-and-public-status-pages) |
| `--data` | `NADI_DATA` | `./data` | Folder of the database |
| `--base-url` | `NADI_BASE_URL` | From the settings | Where your team opens the dashboard. Used for links in alerts |
| `--public-url` | `NADI_PUBLIC_URL` | From the settings | Where visitors open the status pages. Used for links to them |
| | `NADI_LOG` | `nadi=info,warn` | `nadi=debug` shows more |

Where to write them:

| Installed with | File | Then |
| --- | --- | --- |
| The script, on Linux | `/etc/nadi/nadi.env` | `sudo systemctl restart nadi` |
| The script, on macOS | `~/Library/LaunchAgents/id.indev.nadi.plist` | Sign out and in again |
| Docker | `-e NADI_…` or `environment:` | Create the container again |

## Commands

| Command | |
| --- | --- |
| `nadi` | Start |
| `nadi reset-password <email>` | Set [a new password](#a-forgotten-password) |
| `nadi healthcheck` | Exits with 0 if nadi answers. The Docker image uses it |
| `nadi --help` | All flags |

## Settings

Under **Settings**. Only an Admin can change them, except for your own tokens.

| Page | What is there |
| --- | --- |
| General | Name, both addresses, automatic incidents, how long to keep single results (7 to 365 days, 30 at first), the check for updates |
| Branding | Logo and color |
| Email | The mail server, with a test |
| Team | People, invites and teams |
| API and MCP | Tokens. Everyone has their own |
| System | Version and state |

### Logo and color

- **Color**: choose one or enter a hex code. nadi makes it lighter or darker where needed, so text stays
  readable. The colors for up, down and warnings never change.
- **Logo**: SVG, PNG, JPG, WebP or GIF, up to 512 KB. You can add another one for dark backgrounds, and an
  icon for the browser. Use PNG, JPG or GIF if you want it in emails: SVG and WebP are left out there.
- It's used for the dashboard, the sign-in page, status pages and emails. Every status page can have its own.
- A small "© nadi" stays in the footer.

### Updates

Once a day nadi asks GitHub for the newest version, and shows Admins a **New** badge. It sends nothing about
your server or monitors. You can turn it off under **General**.

## People and roles

| | Viewer | Editor | Admin |
| --- | :-: | :-: | :-: |
| See everything about monitoring, but no passwords or keys | ✓ | ✓ | ✓ |
| Change monitors, incidents, maintenance, channels and status pages | | ✓ | ✓ |
| Invite people, change roles, teams and settings | | | ✓ |

**Invite** many people at once: paste their addresses, choose a role, and give each their link. A link works
once, for 7 days. nadi doesn't send it for you.

A **team** gives its role to everyone in it. If someone has more than one role, the highest counts.

## A forgotten password

An Admin can set a new one under **Settings → Team**. Without one, use the server. This prints a new password
and signs that person out everywhere:

With the script, on Linux:

```bash
sudo -u nadi nadi --data /var/lib/nadi reset-password you@example.com
```

With Docker:

```bash
docker exec nadi /nadi reset-password you@example.com
```

On macOS:

```bash
nadi --data ~/Library/Application\ Support/nadi reset-password you@example.com
```
