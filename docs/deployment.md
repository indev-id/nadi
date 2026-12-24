# Deployment

[The README](../README.md#install) has the quick ways to install nadi. This page is about running it well.

nadi is one program with one folder for its data. It needs almost nothing: a small server or a Raspberry Pi
with a 64-bit system is enough. Put it on **another** server than the ones it watches.

## The script

<p align="center">
  <img src="../assets/setup.gif" alt="The install command runs and prints a link. In the browser: 1, create your account. 2, choose Slack and send a test. 3, add shop.acme.test and test it. 4, invite two people. Then the monitor is up." width="820">
</p>

| | Linux with systemd | macOS |
| --- | --- | --- |
| Runs as | The service `nadi`, with its own user | A login item, only reachable from that Mac |
| Settings | `/etc/nadi/nadi.env` | `~/Library/LaunchAgents/id.indev.nadi.plist` |
| Data | `/var/lib/nadi` | `~/Library/Application Support/nadi` |
| Logs | `sudo journalctl -u nadi` | `~/Library/Logs/nadi.log` |

If port 3001 is taken, it uses the next free one. You can choose more when you install:

| Variable | |
| --- | --- |
| `NADI_VERSION` | A certain version, such as `v0.1.0` |
| `NADI_LISTEN`, `NADI_PUBLIC_LISTEN` | The [addresses](configuration.md#when-it-starts), for the first installation |
| `NADI_PREFIX` | Another place than `/usr/local` |
| `NADI_NO_SERVICE=1` | Only the program, without a service |
| `NADI_DOWNLOAD_URL` | Your own copy of the release files |

For example, with separate ports from the start:

```bash
curl -fsSL https://raw.githubusercontent.com/indev-id/nadi/main/install.sh | NADI_PUBLIC_LISTEN=0.0.0.0:3002 sh
```

## Docker Compose

[deploy/docker-compose.yml](../deploy/docker-compose.yml) keeps the dashboard on `127.0.0.1` and opens only the
status pages. Change the two addresses in it, then:

```bash
docker compose up -d
```

The image contains only nadi, runs without root and reports its own health. All data is in the volume at
`/data`. If you use a folder instead of a volume, give it to the user of the image:

```bash
sudo chown 65532:65532 ./data
```

## A private dashboard and public status pages

With one address, everything is on one port. That is fine at home. On the internet, use two:

```mermaid
flowchart LR
    team["Your team<br/>office, VPN, Tailscale"] --> a["<b>:3001</b><br/>dashboard, API, MCP"]
    world["Everyone"] --> proxy["Your proxy<br/>HTTPS"] --> p["<b>:3002</b><br/>status pages, JSON, badges,<br/>share links, heartbeats"]
    a --- nadi["nadi"]
    p --- nadi
```

1. **Set the addresses.** On Linux in `/etc/nadi/nadi.env`:

   ```ini
   NADI_LISTEN=10.0.0.5:3001
   NADI_PUBLIC_LISTEN=127.0.0.1:3002
   NADI_BASE_URL=http://10.0.0.5:3001
   NADI_PUBLIC_URL=https://status.example.com
   ```

   Then `sudo systemctl restart nadi`. With Docker, use the Compose file above.

2. **Point your proxy at port 3002.** With [Caddy](https://caddyserver.com), which also gets the
   certificate:

   ```text
   status.example.com {
       reverse_proxy 127.0.0.1:3002
   }
   ```

   With nginx:

   ```nginx
   location / {
       proxy_pass http://127.0.0.1:3002;
       proxy_set_header Host $host;
       proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
   }
   ```

3. **Check it.** The first command prints `200`, the second `404`:

   ```bash
   curl -s -o /dev/null -w '%{http_code}\n' https://status.example.com/healthz
   ```

   ```bash
   curl -s -o /dev/null -w '%{http_code}\n' https://status.example.com/api/monitors
   ```

Jobs that call a [heartbeat](monitors.md#heartbeat) use the public address too.

### The dashboard behind a proxy

If you put a proxy in front of the dashboard, set `NADI_BASE_URL` to its `https://` address. nadi then marks
its sign-in cookie as secure. The dashboard gets its news over a connection that stays open, so in nginx add
`proxy_buffering off;`.

## Update

**With the script**: run it again. It checks the new version before it replaces the old one, and keeps your
settings and data.

**With Docker**:

```bash
docker pull indevid/nadi
```

Then create the container again, with the same volume. With Compose: `docker compose up -d --pull always`.

The database is updated at the next start. Make a backup first if you may want to go back.

## Back up

Everything is in `nadi.db` in the data folder: monitors, history, people, settings and logos. With the
program `sqlite3`, you can copy it while nadi runs:

```bash
sudo sqlite3 /var/lib/nadi/nadi.db ".backup '/root/nadi-backup.db'"
```

Or stop nadi and copy the whole folder. The file contains the keys of your channels, so keep the copy
private. To restore, stop nadi, delete `nadi.db-wal` and `nadi.db-shm`, put the copy back as `nadi.db`, owned by the user `nadi`, and
start it.

## Watch nadi

nadi can't tell you that its own server stopped. Let it call an address every minute, so that someone outside notices the
silence: [When nadi itself stops](configuration.md#when-nadi-itself-stops). It works behind a firewall too.

Or let something outside look at nadi:

```text
https://status.example.com/healthz
```

## Remove

```bash
curl -fsSL https://raw.githubusercontent.com/indev-id/nadi/main/install.sh | sh -s -- uninstall
```

Your data stays, and the last lines say where.

## If something is wrong

| You see | Do this |
| --- | --- |
| Ping says "ICMP not permitted" | The system doesn't allow pings. The service from the script may. In Docker, add `--sysctl net.ipv4.ping_group_range="0 2147483647"` |
| Links in alerts open the wrong address | Set both addresses under **Settings → General**, or with `NADI_BASE_URL` and `NADI_PUBLIC_URL` |
| "Connection refused" for `localhost` in Docker | `localhost` is the container. Use the name of the service, or `host.docker.internal` |
| The dashboard says that the connection is lost | A proxy closes long connections. See [above](#the-dashboard-behind-a-proxy) |
| Anything else | `NADI_LOG=nadi=debug`, then look at the logs |
