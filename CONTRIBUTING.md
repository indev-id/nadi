# Contributing

Thanks for helping. A report about an outage that nadi missed, or one it made up, is worth as much as code.

- **Issues are public.** Remove addresses, names and keys first.
- **A security problem** is reported [privately](SECURITY.md).
- For anything bigger than a small fix, open an issue first.

[Developing nadi](docs/DEVELOPMENT.md) explains the code, sample data and the design rules.

## Check your change

You need [Rust](https://rustup.rs) and Python 3.

```bash
cargo clippy --all-targets -- -D warnings && cargo test
```

Then start a real server, break things, and look at what it does. It takes a few minutes:

```bash
cargo build && python3 tests/live.py && python3 tests/alerts.py && python3 tests/reliability.py && python3 tests/certificates.py
```

## Add a channel

1. Its message in [src/notify/channels.rs](src/notify/channels.rs)
2. Its form in `KINDS` in [web/app.js](web/app.js)
3. Its official logo in [web/channels](web/channels)
4. A line in [docs/notifications.md](docs/notifications.md) and in the README

## What must stay true

- An outage is never missed in silence, and "back up" never arrives before "down".
- The public address can't read or change anything private.
- Secrets are never sent to a Viewer, a visitor or an assistant.
- nadi stays one small program. A new dependency needs a good reason.
- An update keeps the data of every older version.

## License

nadi is under the [MIT license](LICENSE). By contributing you agree that your work is published under it.
