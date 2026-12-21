# Chibi Mail

A native desktop mail client written in Rust with `egui`/`eframe`. It includes IMAP and SMTP support, OAuth-related helpers, a local SQLite message store, MIME parsing, HTML sanitization, account settings, and compose/read interfaces.

## Build and run

```bash
cargo build --release
cargo run --release
```

User configuration, authentication tokens, and the mail database are stored outside this source tree.
