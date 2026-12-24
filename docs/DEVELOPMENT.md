# Developing nadi

## Layout

```
src/
  main.rs          CLI, listeners (admin / public), middleware
  app.rs           shared state and settings
  limits.rs        attempt limits for sign-in and subscribe
  db.rs            SQLite pool + migrations (PRAGMA user_version)
  engine/          scheduler (one task per monitor), checks, batched writer; state.rs decides what each result means;
                   domain.rs asks registries (RDAP, then WHOIS), json_value.rs reads a value in JSON
  alive.rs         the call every minute that shows that nadi itself still runs
  elsewhere.rs     the second location: asking another nadi, and answering one
  lang.rs          English and Indonesian texts of status pages and their emails. A test finds missing translations
  notify/          alert queues with retries, 14 channel types, SMTP; outside.rs guards requests to strangers' addresses
  api/             admin REST API (/api/*)
  public.rs        public routes: status pages, JSON, subscribe, share, badges, push
  mcp.rs           MCP server (JSON-RPC over POST /mcp)
  brand.rs         logo uploads, main color, readable light/dark shades
  demo.rs          `nadi demo`: sample data and simulated checks
  markdown.rs      safe Markdown rendering (raw HTML is escaped)
web/               dashboard UI: vanilla ES modules, embedded at compile time
  app.js           screens and routes
  lib.js           templating, API calls, charts, icons, form fields
  ui.js            menus, dropdowns, group picker, code editor and code blocks
  app.css          dashboard styles; public.css is for status pages
brand/             logo generator and brand assets
assets/            pictures for the README and docs
docs/              what you're reading
deploy/            systemd unit, docker-compose, Caddyfile
```

## Run locally

```sh
cargo build
./target/debug/nadi --data ./data --dev-assets web
```

`--dev-assets web` serves the UI from disk, so edits to `web/*` show up on reload without rebuilding. Without it the embedded copy is used.

To work with sample data in every state (recreated on each start in `./data/demo`):

```sh
./target/debug/nadi demo --dev-assets web
```

This is only for development and isn't listed in `nadi --help`. Sign in with `admin@acme.test`, `editor@acme.test` or `viewer@acme.test` with the password `nadi-demo`. Add new states to `MONITORS`, `INCIDENTS` or `pages()` in `src/demo.rs`.

To walk through the first-run setup, start with an empty data folder. Delete the folder to start over:

```sh
./target/debug/nadi --data ./data/fresh --listen 127.0.0.1:3020 --dev-assets web
```

The check for new releases is in `src/updates.rs`. The demo never goes online, so it shows a made-up newer version to make the **New** badge visible.

Empty pages show an outline of what they will hold. The outlines are in `web/ghost.js`; add one there when you add a page.

To test the installer without a release, put `install.sh`, `nadi-<target>.tar.gz` and `SHA256SUMS` on any web server and set `NADI_DOWNLOAD_URL` to it.

To try split listeners locally:

```sh
./target/debug/nadi --data ./data --listen 127.0.0.1:3001 --public-listen 127.0.0.1:3002
```

## Checks

```sh
cargo test                                      # rules and storage
cargo build && python3 tests/live.py            # a real server: secrets, pages, restarts, abuse (1 min)
python3 tests/alerts.py                        # reminders, own messages, nothing lost in a crash (1 min)
python3 tests/reliability.py                   # second location, domains, JSON values, subscribers (1 min)
python3 tests/certificates.py                  # SSL certificates, redirects, mail servers (needs openssl)
cargo clippy --all-targets -- -D warnings
for f in web/*.js; do cp "$f" "/tmp/$(basename "$f" .js).mjs"; node --check "/tmp/$(basename "$f" .js).mjs"; done
```

## Brand assets

The logo is the word "nadi". `brand/generate.mjs` draws it from one heavy stroke of even width, without a font: `a` is the bowl letter mirrored and `d` is the same letter turned upside down, each with a thin cut where the bowl returns to the stem. The browser icon is the first letter. The script writes the SVGs in `brand/` and `web/`, `web/brand.js` and `src/logo.svg`.

```sh
node brand/generate.mjs
```

Open `brand/preview.html` to see every variant, including the animated logo.

## Design rules

- Quiet when healthy, loud when something is wrong. Black and white stay the main colors for text, buttons and surfaces.
- Color has three jobs. State: green, amber, red and blue for up, degraded, down and maintenance, also used for switches that are on. Identity: people, teams and tags get one of eight steady colors from `hue()`. Place: each section tints its icon. Never use a state color for anything else, and never rely on color alone; add a word or an icon.
- Chart fills are the `--f-*` variables, checked for color blindness and contrast on both backgrounds. Keep text at 4.5:1 or better.
- Hairlines that run edge to edge organize a page, not floating cards. Rows, forms and panes share the same rules; use a box only for a control or a preview.
- Every page starts with `pageHead()` or `bar()`: section icon, breadcrumb, and the page's actions on the right.
- Type is Inter at 400 and 500. Nothing is bolder. The font is in `web/fonts/` with its license (SIL OFL).
- Write a plain `<select>` and `ui.js` turns it into the styled dropdown. The native element keeps the value, so forms work as usual.
- The "© nadi" credit in the dashboard and status page footers is not part of branding and always shows.
