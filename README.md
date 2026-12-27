# Chibi Mail

Chibi Mail is a desktop mail workspace written in Rust with `egui`/`eframe`.

## Demo mode

```bash
cargo run -- --demo
```

`--demo` uses synthetic, in-memory messages. It does not read account configuration, request credentials, contact mail servers, or send email. **Send demo** validates a message and stores it in the local Sent folder; **Save draft** stores a local draft.

## Live mode and isolated paths

With no flags, Chibi Mail opens the saved profile in the platform project data directory (`.local/share/chibimail` on Linux). It reconnects the IMAP, SMTP, OAuth, MIME, and SQLite backends using `config.json` and `chibi-mail.db` in that directory:

```bash
cargo run
```

`--live` explicitly selects the same live mode. For isolated testing, pass both profile paths with `--live`:

```bash
cargo run -- --live \
  --config-dir /tmp/chibi-live/config \
  --db-dir /tmp/chibi-live/db
```

This reads `/tmp/chibi-live/config/config.json` and creates/uses `/tmp/chibi-live/db/chibi-mail.db`. Use `--db-path /path/to/mail.db` instead of `--db-dir` to select the database file directly. `CHIBI_MAIL_CONFIG_DIR` and `CHIBI_MAIL_DB_DIR` are also supported as fallbacks. Only use isolated test profiles with dummy accounts; real credentials and mailboxes are never needed for development.

Use **Settings → Add account** for custom IMAP/SMTP or OAuth setup. Live mode supports message listing and reading, flags, archive/trash moves, search, drafts, and SMTP compose.

For a network-free SQLite workflow, set `CHIBI_MAIL_OFFLINE=1`. Offline mode reads and writes the selected SQLite database, including cached messages, attachments, flags, moves, search, and drafts. SMTP sending is disabled in this mode.

## Build and verify

```bash
cargo fmt -- --check
cargo check --all-targets
cargo test --all-targets
cargo build
```

The tests cover CLI path isolation, MIME parsing and sanitization, attachment bytes, SMTP/RFC 822 composition, and file-backed SQLite round trips.
