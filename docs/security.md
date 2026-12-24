# Security

nadi knows where your services are and how to reach your team. This page says how it protects that, and what it
can't do. To report a problem, see [SECURITY.md](../SECURITY.md).

## What to do yourself

1. **Finish the setup right after you install nadi.** The first person to open it becomes the Admin.
2. **Keep the dashboard private**, and open only the [public address](deployment.md#a-private-dashboard-and-public-status-pages)
   to the internet.
3. **Use HTTPS** for everything that leaves your network. nadi doesn't do it itself: put a proxy in front.
4. **Give everyone the smallest role** that works for them, and scripts their own tokens.
5. **Keep the data folder and its backups private.**

## How nadi protects you

**Two separate addresses.** The public one has no sign-in, no API, no MCP and no settings. They answer `404`
there, whatever a proxy sends.

**Sign-in**
- Passwords are stored as Argon2 hashes, tokens and invites only as hashes
- After 10 wrong tries for one account from one place, or 100 from everywhere, sign-in waits up to 15 minutes
- A session ends after 30 days without use. A password reset ends all of them
- An invite works once, for 7 days

**Secrets**
- Keys of channels and passwords of monitors are never shown to a Viewer or to an assistant
- With the script on Linux, only the user `nadi` can read the data folder

**Status pages**
- Visitors never see addresses, error messages, tags or internal incidents
- Subscribing has limits, so nobody can use your server to flood someone with emails
- A visitor's webhook must be on the public internet, so it can't reach into your network

**The service** runs without root. On Linux, systemd also takes away its access to homes, devices and the rest
of the system. The Docker image contains nothing but nadi.

**The installer** checks every download against its checksum, and tries the new version before it replaces the
old one.

**The key of a second location** only allows checks of public addresses. nadi refuses private ones, so the key doesn't
open your network. It is stored as a hash and shown once.

## What is not protected

- **The database is not encrypted.** Whoever can read `nadi.db` can read the keys of your channels, the
  mail password and the sign-ins of your monitors.
- **An Editor can reach your network.** Monitors and channels may call any address that the server can reach.
  That is what they are for, so give this role only to people you trust.
- **Heartbeat addresses and share links need no sign-in.** Whoever has one can use it.
- **There is no second factor and no single sign-on.** Use a VPN or a proxy that asks for one.
- **Someone can lock an account for a while** with 100 wrong passwords. Keep the dashboard private to prevent it.
- **The checksum comes from the same place as the download.** It finds broken downloads, not a stolen release
  account.

## What leaves your server

The checks and messages that you set up, and once a day a question to GitHub for the newest version. It
contains nothing about you, and you can turn it off under **Settings → General**. There is no tracking.

Two things only happen when you set them up:

- **The call every minute** goes to the address under **Settings → Reliability**, with nothing in it.
- **A second location** gets the settings of a monitor when it fails: the address, headers, body and password. Only use a
  server that you trust, over `https`, or turn it off for that monitor.

Domain monitors send the name of the domain to its public registry.
