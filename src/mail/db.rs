use std::path::Path;

use rusqlite::{params, Connection};

use crate::error::{MailError, Result};
use crate::types::{Attachment, Draft, Message, MessageSummary};

/// Local SQLite cache: message metadata + bodies for offline reading and
/// full-text search. Wrapped in a Mutex inside AppState.
pub struct Db {
    pub conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path).map_err(|e| MailError::Db(format!("open db: {e}")))?;
        let db = Db { conn };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        db.init_schema()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Db> {
        let conn =
            Connection::open_in_memory().map_err(|e| MailError::Db(format!("memory db: {e}")))?;
        let db = Db { conn };
        db.init_schema()?;
        Ok(db)
    }

    /// Create tables + FTS index. Idempotent.
    ///
    /// The core tables (`messages`, `attachments`, `drafts`) are created
    /// strictly. The FTS5 index and its sync triggers are created
    /// best-effort: if FTS5 is unavailable the schema still works and
    /// [`Db::search`] falls back to a `LIKE` scan.
    pub fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS messages (
                account_id     TEXT    NOT NULL,
                mailbox        TEXT    NOT NULL,
                uid            INTEGER NOT NULL,
                thread_id      TEXT    NOT NULL DEFAULT '',
                from_name      TEXT    NOT NULL DEFAULT '',
                from_email     TEXT    NOT NULL DEFAULT '',
                "to"           TEXT    NOT NULL DEFAULT '',
                subject        TEXT    NOT NULL DEFAULT '',
                snippet        TEXT    NOT NULL DEFAULT '',
                date           TEXT    NOT NULL DEFAULT '',
                unread         INTEGER NOT NULL DEFAULT 0,
                flagged        INTEGER NOT NULL DEFAULT 0,
                has_attachment INTEGER NOT NULL DEFAULT 0,
                body_text      TEXT,
                body_html      TEXT,
                message_id     TEXT,
                PRIMARY KEY(account_id, mailbox, uid)
            );

            CREATE TABLE IF NOT EXISTS attachments (
                account_id TEXT    NOT NULL,
                mailbox    TEXT    NOT NULL,
                uid        INTEGER NOT NULL,
                part_id    TEXT    NOT NULL,
                filename   TEXT    NOT NULL DEFAULT '',
                mime       TEXT    NOT NULL DEFAULT '',
                size       INTEGER NOT NULL DEFAULT 0,
                data       BLOB,
                PRIMARY KEY(account_id, mailbox, uid, part_id)
            );

            CREATE TABLE IF NOT EXISTS drafts (
                id              TEXT    PRIMARY KEY,
                account_id      TEXT    NOT NULL DEFAULT '',
                to_addr         TEXT    NOT NULL DEFAULT '',
                cc              TEXT    NOT NULL DEFAULT '',
                bcc             TEXT    NOT NULL DEFAULT '',
                subject         TEXT    NOT NULL DEFAULT '',
                body            TEXT    NOT NULL DEFAULT '',
                in_reply_to     TEXT    NOT NULL DEFAULT '',
                references_json TEXT    NOT NULL DEFAULT '[]',
                is_reply        INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_messages_account_mailbox
                ON messages(account_id, mailbox);
            CREATE INDEX IF NOT EXISTS idx_drafts_account
                ON drafts(account_id);
            "#,
        )?;
        let _ = self
            .conn
            .execute("ALTER TABLE attachments ADD COLUMN data BLOB", []);

        // FTS5 external-content index over the messages table. Best-effort:
        // a failure here (e.g. FTS5 not compiled in) leaves the table absent
        // and search() degrades to LIKE.
        if self
            .conn
            .execute_batch(
                r#"
                CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                    subject, from_name, from_email, body_text, snippet,
                    content='messages', content_rowid='rowid'
                );
                "#,
            )
            .is_ok()
        {
            // Keep the index in sync with messages via triggers. These only
            // exist when the FTS table does, so they are safe to create here.
            let _ = self.conn.execute_batch(
                r#"
                CREATE TRIGGER IF NOT EXISTS messages_fts_ai AFTER INSERT ON messages BEGIN
                    INSERT INTO messages_fts(rowid, subject, from_name, from_email, body_text, snippet)
                    VALUES (new.rowid, new.subject, new.from_name, new.from_email, new.body_text, new.snippet);
                END;
                CREATE TRIGGER IF NOT EXISTS messages_fts_ad AFTER DELETE ON messages BEGIN
                    INSERT INTO messages_fts(messages_fts, rowid, subject, from_name, from_email, body_text, snippet)
                    VALUES ('delete', old.rowid, old.subject, old.from_name, old.from_email, old.body_text, old.snippet);
                END;
                CREATE TRIGGER IF NOT EXISTS messages_fts_au AFTER UPDATE ON messages BEGIN
                    INSERT INTO messages_fts(messages_fts, rowid, subject, from_name, from_email, body_text, snippet)
                    VALUES ('delete', old.rowid, old.subject, old.from_name, old.from_email, old.body_text, old.snippet);
                    INSERT INTO messages_fts(rowid, subject, from_name, from_email, body_text, snippet)
                    VALUES (new.rowid, new.subject, new.from_name, new.from_email, new.body_text, new.snippet);
                END;
                "#,
            );
        }

        Ok(())
    }

    /// Whether the FTS5 index table exists (and is therefore usable).
    fn fts_available(&self) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='messages_fts'",
            (),
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Build a safe FTS5 MATCH expression: each whitespace-separated token is
    /// wrapped as a quoted phrase (internal quotes doubled), so user input can
    /// never inject FTS syntax. Tokens are implicitly AND-ed.
    fn fts_escape(query: &str) -> String {
        query
            .split_whitespace()
            .map(|tok| format!("\"{}\"", tok.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Map a result row (uid, thread_id, mailbox, from_name, from_email, to,
    /// subject, snippet, date, unread, flagged, has_attachment) into a
    /// MessageSummary. Shared by list/search paths.
    fn summary_from_row(row: &rusqlite::Row) -> rusqlite::Result<MessageSummary> {
        Ok(MessageSummary {
            uid: row.get::<_, i64>("uid")? as u32,
            thread_id: row.get("thread_id")?,
            mailbox: row.get("mailbox")?,
            from_name: row.get("from_name")?,
            from_email: row.get("from_email")?,
            to: row.get("to")?,
            subject: row.get("subject")?,
            snippet: row.get("snippet")?,
            date: row.get("date")?,
            unread: row.get("unread")?,
            flagged: row.get("flagged")?,
            has_attachment: row.get("has_attachment")?,
        })
    }

    /// Insert or update a cached message (metadata + optional bodies).
    ///
    /// The FTS5 index is kept in sync automatically by the `messages` triggers
    /// created in [`Db::init_schema`]; this method never touches the FTS table
    /// directly, so it works whether or not FTS5 is available.
    pub fn upsert_message(
        &self,
        account_id: &str,
        m: &MessageSummary,
        body_text: Option<&str>,
        body_html: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            r#"
            INSERT INTO messages
                (account_id, mailbox, uid, thread_id, from_name, from_email, "to", subject,
                 snippet, date, unread, flagged, has_attachment, body_text, body_html, message_id)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
            ON CONFLICT(account_id, mailbox, uid) DO UPDATE SET
                thread_id      = excluded.thread_id,
                from_name      = excluded.from_name,
                from_email     = excluded.from_email,
                "to"           = excluded."to",
                subject        = excluded.subject,
                snippet        = excluded.snippet,
                date           = excluded.date,
                unread         = excluded.unread,
                flagged        = excluded.flagged,
                has_attachment = excluded.has_attachment,
                body_text      = COALESCE(excluded.body_text, messages.body_text),
                body_html      = COALESCE(excluded.body_html, messages.body_html),
                message_id     = COALESCE(excluded.message_id, messages.message_id)
            "#,
            params![
                account_id,
                m.mailbox,
                m.uid as i64,
                m.thread_id,
                m.from_name,
                m.from_email,
                m.to,
                m.subject,
                m.snippet,
                m.date,
                m.unread,
                m.flagged,
                m.has_attachment,
                body_text,
                body_html,
                None::<&str>,
            ],
        )?;
        Ok(())
    }

    pub fn upsert_full_message(&self, account_id: &str, message: &Message) -> Result<()> {
        let summary = MessageSummary {
            uid: message.uid,
            thread_id: message.thread_id.clone(),
            mailbox: message.mailbox.clone(),
            from_name: message.from_name.clone(),
            from_email: message.from_email.clone(),
            to: message.to.clone(),
            subject: message.subject.clone(),
            snippet: String::new(),
            date: message.date.clone(),
            unread: message.unread,
            flagged: message.flagged,
            has_attachment: !message.attachments.is_empty(),
        };
        self.upsert_message(
            account_id,
            &summary,
            Some(&message.body_text),
            Some(&message.body_html),
        )?;
        self.conn.execute(
            "UPDATE messages SET message_id = ?1 WHERE account_id = ?2 AND mailbox = ?3 AND uid = ?4",
            params![message.message_id, account_id, message.mailbox, message.uid as i64],
        )?;
        for attachment in &message.attachments {
            self.conn.execute(
                "INSERT OR REPLACE INTO attachments
                    (account_id, mailbox, uid, part_id, filename, mime, size, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    account_id,
                    message.mailbox,
                    message.uid as i64,
                    attachment.part_id,
                    attachment.filename,
                    attachment.mime,
                    attachment.size as i64,
                    attachment.data.as_deref(),
                ],
            )?;
        }
        Ok(())
    }

    /// Load the attachments cached for a message (metadata only; `data` is
    /// populated lazily by the caller when the message is opened).
    fn attachments_for(
        &self,
        account_id: &str,
        mailbox: &str,
        uid: u32,
    ) -> Result<Vec<Attachment>> {
        let mut stmt = self.conn.prepare(
            "SELECT part_id, filename, mime, size, data
             FROM attachments
             WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3
             ORDER BY part_id",
        )?;
        let rows = stmt.query_map(params![account_id, mailbox, uid as i64], |row| {
            Ok(Attachment {
                part_id: row.get("part_id")?,
                filename: row.get("filename")?,
                mime: row.get("mime")?,
                size: row.get::<_, i64>("size")? as u64,
                data: row.get::<_, Option<Vec<u8>>>("data")?,
            })
        })?;
        let mut out = Vec::new();
        for a in rows {
            out.push(a?);
        }
        Ok(out)
    }

    /// Reconstruct a full [`Message`] from the cache for offline reading.
    ///
    /// Returns `None` when the message is not cached. Fields not stored in the
    /// cache schema (`cc`, `in_reply_to`, `references`) come back empty; the
    /// attachments list is metadata-only (`data` is `None`).
    pub fn get_message(
        &self,
        account_id: &str,
        mailbox: &str,
        uid: u32,
    ) -> Result<Option<Message>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT thread_id, from_name, from_email, "to", subject, date, message_id,
                   body_text, body_html, unread, flagged
            FROM messages
            WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3
            "#,
        )?;
        let mut rows = stmt.query(params![account_id, mailbox, uid as i64])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let msg = Message {
            uid,
            thread_id: row.get("thread_id")?,
            mailbox: mailbox.to_string(),
            from_name: row.get("from_name")?,
            from_email: row.get("from_email")?,
            to: row.get("to")?,
            cc: String::new(),
            subject: row.get("subject")?,
            date: row.get("date")?,
            message_id: row
                .get::<_, Option<String>>("message_id")?
                .unwrap_or_default(),
            in_reply_to: String::new(),
            references: Vec::new(),
            body_text: row
                .get::<_, Option<String>>("body_text")?
                .unwrap_or_default(),
            body_html: row
                .get::<_, Option<String>>("body_html")?
                .unwrap_or_default(),
            attachments: self.attachments_for(account_id, mailbox, uid)?,
            unread: row.get("unread")?,
            flagged: row.get("flagged")?,
        };
        Ok(Some(msg))
    }

    /// List cached messages for a mailbox, newest first.
    pub fn list_messages(
        &self,
        account_id: &str,
        mailbox: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<MessageSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid, thread_id, mailbox, from_name, from_email, \"to\", subject, snippet, date,
                    unread, flagged, has_attachment
             FROM messages
             WHERE account_id = ?1 AND mailbox = ?2
             ORDER BY date DESC, rowid DESC
             LIMIT ?3 OFFSET ?4",
        )?;
        let rows = stmt.query_map(
            params![account_id, mailbox, limit as i64, offset as i64],
            |row| Self::summary_from_row(row),
        )?;
        let mut out = Vec::new();
        for m in rows {
            out.push(m?);
        }
        Ok(out)
    }

    /// Full-text search across cached messages for an account.
    ///
    /// Uses the FTS5 index when available (query tokens are escaped so user
    /// input cannot break MATCH syntax); falls back to a `LIKE` scan on
    /// subject / from_name / from_email / body_text when FTS is unavailable or
    /// the MATCH query fails for any reason.
    pub fn search(&self, account_id: &str, query: &str, limit: u32) -> Result<Vec<MessageSummary>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }

        if self.fts_available()? {
            let fts_query = Self::fts_escape(query);
            if !fts_query.is_empty() {
                if let Ok(rows) = self.search_fts(account_id, &fts_query, limit) {
                    return Ok(rows);
                }
            }
        }

        self.search_like(account_id, query, limit)
    }

    /// FTS5-backed search: join the index back to `messages` to filter by
    /// account and return full summaries.
    fn search_fts(
        &self,
        account_id: &str,
        fts_query: &str,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT m.uid, m.thread_id, m.mailbox, m.from_name, m.from_email, m."to", m.subject,
                   m.snippet, m.date, m.unread, m.flagged, m.has_attachment
            FROM messages m
            JOIN messages_fts ON messages_fts.rowid = m.rowid
            WHERE messages_fts MATCH ?1 AND m.account_id = ?2
            ORDER BY m.date DESC, m.rowid DESC
            LIMIT ?3
            "#,
        )?;
        let rows = stmt.query_map(params![fts_query, account_id, limit as i64], |row| {
            Self::summary_from_row(row)
        })?;
        let mut out = Vec::new();
        for m in rows {
            out.push(m?);
        }
        Ok(out)
    }

    /// `LIKE`-based fallback search used when FTS5 is unavailable.
    fn search_like(
        &self,
        account_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        let pat = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
        let mut stmt = self.conn.prepare(
            "SELECT uid, thread_id, mailbox, from_name, from_email, \"to\", subject, snippet, date,
                    unread, flagged, has_attachment
             FROM messages
             WHERE account_id = ?1
               AND (subject LIKE ?2 ESCAPE '\\'
                    OR from_name LIKE ?2 ESCAPE '\\'
                    OR from_email LIKE ?2 ESCAPE '\\'
                    OR body_text LIKE ?2 ESCAPE '\\')
             ORDER BY date DESC, rowid DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![account_id, pat, limit as i64], |row| {
            Self::summary_from_row(row)
        })?;
        let mut out = Vec::new();
        for m in rows {
            out.push(m?);
        }
        Ok(out)
    }

    pub fn move_message(
        &self,
        account_id: &str,
        mailbox: &str,
        uid: u32,
        target: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE OR REPLACE messages SET mailbox = ?1
             WHERE account_id = ?2 AND mailbox = ?3 AND uid = ?4",
            params![target, account_id, mailbox, uid as i64],
        )?;
        self.conn.execute(
            "UPDATE OR REPLACE attachments SET mailbox = ?1
             WHERE account_id = ?2 AND mailbox = ?3 AND uid = ?4",
            params![target, account_id, mailbox, uid as i64],
        )?;
        Ok(())
    }

    /// Toggle the `unread` or `flagged` flag on a cached message.
    pub fn set_flag(
        &self,
        account_id: &str,
        mailbox: &str,
        uid: u32,
        flag: &str,
        value: bool,
    ) -> Result<()> {
        let sql = match flag {
            "unread" => {
                "UPDATE messages SET unread = ?1
                 WHERE account_id = ?2 AND mailbox = ?3 AND uid = ?4"
            }
            "flagged" => {
                "UPDATE messages SET flagged = ?1
                 WHERE account_id = ?2 AND mailbox = ?3 AND uid = ?4"
            }
            other => return Err(MailError::Other(format!("unknown flag: {other}"))),
        };
        self.conn
            .execute(sql, params![value, account_id, mailbox, uid as i64])?;
        Ok(())
    }

    /// Insert or update a draft (keyed by its id).
    pub fn save_draft(&self, d: &Draft) -> Result<()> {
        let references_json = serde_json::to_string(&d.references)?;
        self.conn.execute(
            r#"
            INSERT INTO drafts
                (id, account_id, to_addr, cc, bcc, subject, body, in_reply_to, references_json, is_reply)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(id) DO UPDATE SET
                account_id      = excluded.account_id,
                to_addr         = excluded.to_addr,
                cc              = excluded.cc,
                bcc             = excluded.bcc,
                subject         = excluded.subject,
                body            = excluded.body,
                in_reply_to     = excluded.in_reply_to,
                references_json = excluded.references_json,
                is_reply        = excluded.is_reply
            "#,
            params![
                d.id,
                d.account_id,
                d.to,
                d.cc,
                d.bcc,
                d.subject,
                d.body,
                d.in_reply_to,
                references_json,
                d.is_reply,
            ],
        )?;
        Ok(())
    }

    /// List all drafts for an account, ordered by id.
    #[allow(dead_code)]
    pub fn list_drafts(&self, account_id: &str) -> Result<Vec<Draft>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, to_addr, cc, bcc, subject, body, in_reply_to, references_json, is_reply
             FROM drafts
             WHERE account_id = ?1
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![account_id], |row| {
            let references_json: String = row.get("references_json")?;
            let references: Vec<String> =
                serde_json::from_str(&references_json).unwrap_or_default();
            Ok(Draft {
                id: row.get("id")?,
                account_id: row.get("account_id")?,
                to: row.get("to_addr")?,
                cc: row.get("cc")?,
                bcc: row.get("bcc")?,
                subject: row.get("subject")?,
                body: row.get("body")?,
                in_reply_to: row.get("in_reply_to")?,
                references,
                is_reply: row.get("is_reply")?,
            })
        })?;
        let mut out = Vec::new();
        for d in rows {
            out.push(d?);
        }
        Ok(out)
    }

    /// Delete a draft by id.
    #[allow(dead_code)]
    pub fn delete_draft(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM drafts WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Drop all cached messages (and their attachments) for a mailbox.
    ///
    /// The `messages` delete trigger keeps the FTS5 index in sync.
    #[allow(dead_code)]
    pub fn clear_mailbox(&self, account_id: &str, mailbox: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM messages WHERE account_id = ?1 AND mailbox = ?2",
            params![account_id, mailbox],
        )?;
        self.conn.execute(
            "DELETE FROM attachments WHERE account_id = ?1 AND mailbox = ?2",
            params![account_id, mailbox],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Db;
    use crate::types::{Attachment, Message, MessageSummary};

    fn message() -> Message {
        Message {
            uid: 7,
            thread_id: "thread-1".to_string(),
            mailbox: "INBOX".to_string(),
            from_name: "Alice".to_string(),
            from_email: "alice@example.test".to_string(),
            to: "bob@example.test".to_string(),
            cc: String::new(),
            subject: "SQLite flow".to_string(),
            date: "Sun, 27 Dec 2026 07:00:00 +0000".to_string(),
            message_id: "<sqlite@example.test>".to_string(),
            in_reply_to: String::new(),
            references: Vec::new(),
            body_text: "Cached body".to_string(),
            body_html: "<p>Cached body</p>".to_string(),
            attachments: vec![Attachment {
                part_id: "0".to_string(),
                filename: "hello.bin".to_string(),
                mime: "application/octet-stream".to_string(),
                size: 4,
                data: Some(vec![0, 1, 2, 255]),
            }],
            unread: true,
            flagged: true,
        }
    }

    fn summary(message: &Message) -> MessageSummary {
        MessageSummary {
            uid: message.uid,
            thread_id: message.thread_id.clone(),
            mailbox: message.mailbox.clone(),
            from_name: message.from_name.clone(),
            from_email: message.from_email.clone(),
            to: message.to.clone(),
            subject: message.subject.clone(),
            snippet: String::new(),
            date: message.date.clone(),
            unread: message.unread,
            flagged: message.flagged,
            has_attachment: true,
        }
    }

    #[test]
    fn file_backed_sqlite_round_trip_preserves_message_and_attachment() {
        let path =
            std::env::temp_dir().join(format!("chibi-mail-sqlite-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let db = Db::open(&path).unwrap();
            let message = message();
            db.upsert_full_message("account", &message).unwrap();
            db.upsert_message("account", &summary(&message), None, None)
                .unwrap();
        }
        let db = Db::open(&path).unwrap();
        let loaded = db
            .get_message("account", "INBOX", 7)
            .unwrap()
            .expect("message should be cached");
        assert_eq!(loaded.body_text, "Cached body");
        assert_eq!(loaded.attachments.len(), 1);
        assert_eq!(
            loaded.attachments[0].data.as_deref(),
            Some(&[0, 1, 2, 255][..])
        );
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn drafts_and_mailbox_cleanup_use_in_memory_sqlite() {
        let db = Db::in_memory().unwrap();
        let draft = crate::types::Draft {
            id: "draft-1".to_string(),
            account_id: "account".to_string(),
            to: "bob@example.test".to_string(),
            subject: "Draft".to_string(),
            body: "Draft body".to_string(),
            ..Default::default()
        };
        db.save_draft(&draft).unwrap();
        assert_eq!(db.list_drafts("account").unwrap().len(), 1);
        db.delete_draft("draft-1").unwrap();
        assert!(db.list_drafts("account").unwrap().is_empty());

        db.upsert_full_message("account", &message()).unwrap();
        db.clear_mailbox("account", "INBOX").unwrap();
        assert!(db.get_message("account", "INBOX", 7).unwrap().is_none());
    }

    #[test]
    fn legacy_attachment_schema_is_upgraded_without_losing_rows() {
        let path = std::env::temp_dir().join(format!(
            "chibi-mail-legacy-schema-{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE attachments (
                    account_id TEXT NOT NULL,
                    mailbox TEXT NOT NULL,
                    uid INTEGER NOT NULL,
                    part_id TEXT NOT NULL,
                    filename TEXT NOT NULL DEFAULT '',
                    mime TEXT NOT NULL DEFAULT '',
                    size INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY(account_id, mailbox, uid, part_id)
                );
                INSERT INTO attachments
                    (account_id, mailbox, uid, part_id, filename, mime, size)
                VALUES ('account', 'INBOX', 7, '0', 'hello.bin', 'application/octet-stream', 4);",
            )
            .unwrap();
        }
        {
            let db = Db::open(&path).unwrap();
            let mut stmt = db.conn.prepare("PRAGMA table_info(attachments)").unwrap();
            let columns = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert!(columns.iter().any(|column| column == "data"));
            let count: i64 = db
                .conn
                .query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 1);
        }
        let _ = std::fs::remove_file(&path);
    }
}
