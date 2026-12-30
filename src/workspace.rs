use std::cmp::Reverse;

use chrono::{DateTime, Duration, Utc};

use crate::types::Attachment;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    Inbox,
    Starred,
    Sent,
    Drafts,
    Archive,
    Trash,
    Other,
}

impl Folder {
    pub const ALL: [Folder; 7] = [
        Folder::Inbox,
        Folder::Starred,
        Folder::Sent,
        Folder::Drafts,
        Folder::Archive,
        Folder::Trash,
        Folder::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Folder::Inbox => "Inbox",
            Folder::Starred => "Starred",
            Folder::Sent => "Sent",
            Folder::Drafts => "Drafts",
            Folder::Archive => "Archive",
            Folder::Trash => "Trash",
            Folder::Other => "Other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Trash,
    Other,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub location: Location,
    pub from_name: String,
    pub from_email: String,
    pub to: String,
    pub subject: String,
    pub preview: String,
    pub body: String,
    pub received_at: DateTime<Utc>,
    pub unread: bool,
    pub starred: bool,
    pub attachments: Vec<Attachment>,
    pub has_attachment: bool,
    pub cc: String,
    pub body_html: String,
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
}

impl Message {
    pub fn synthetic(
        id: &str,
        location: Location,
        from_name: &str,
        from_email: &str,
        subject: &str,
        body: &str,
        minutes_ago: i64,
    ) -> Self {
        Self {
            id: id.to_string(),
            location,
            from_name: from_name.to_string(),
            from_email: from_email.to_string(),
            to: "alex@example.test".to_string(),
            subject: subject.to_string(),
            preview: body.lines().next().unwrap_or(body).to_string(),
            body: body.to_string(),
            received_at: Utc::now() - Duration::minutes(minutes_ago),
            unread: true,
            starred: false,
            attachments: Vec::new(),
            has_attachment: false,
            cc: String::new(),
            body_html: String::new(),
            message_id: String::new(),
            in_reply_to: String::new(),
            references: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub draft_id: Option<String>,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub is_reply: bool,
}

impl Draft {
    pub fn new(to: &str, subject: &str, body: &str) -> Self {
        Self {
            to: to.to_string(),
            subject: subject.to_string(),
            body: body.to_string(),
            ..Default::default()
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.to.trim().is_empty() {
            return Err("Enter a valid recipient".to_string());
        }
        crate::mail::smtp::validate_recipient_list(&self.to)
            .map_err(|error| format!("Enter a valid recipient: {error}"))?;
        let recipients = crate::mail::smtp::parse_address_list(&self.to)
            .map_err(|error| format!("Enter a valid recipient: {error}"))?;
        if recipients.is_empty() {
            return Err("Enter a valid recipient".to_string());
        }
        for (label, value) in [("cc", &self.cc), ("bcc", &self.bcc)] {
            if !value.trim().is_empty() {
                crate::mail::smtp::validate_recipient_list(value)
                    .map_err(|error| format!("Enter a valid {label}: {error}"))?;
            }
        }
        if self.subject.trim().is_empty() {
            return Err("Add a subject".to_string());
        }
        if self.body.trim().is_empty() {
            return Err("Write a message".to_string());
        }
        Ok(())
    }
}

pub struct Workspace {
    pub messages: Vec<Message>,
    pub folder: Folder,
    pub selected_id: Option<String>,
    pub search: String,
    pub live_search_active: bool,
    next_id: u64,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::demo()
    }
}

impl Workspace {
    pub fn demo() -> Self {
        Self::with_messages(demo_messages())
    }

    pub fn with_messages(messages: Vec<Message>) -> Self {
        Self {
            messages,
            folder: Folder::Inbox,
            selected_id: None,
            search: String::new(),
            live_search_active: false,
            next_id: 1,
        }
    }

    pub fn set_folder(&mut self, folder: Folder) {
        self.folder = folder;
        self.selected_id = None;
        self.search.clear();
        self.live_search_active = false;
    }

    pub fn visible_messages(&self) -> Vec<&Message> {
        let query = self.search.trim().to_lowercase();
        let mut messages = if self.live_search_active {
            self.messages.iter().collect::<Vec<_>>()
        } else {
            self.messages
                .iter()
                .filter(|message| match self.folder {
                    Folder::Inbox => message.location == Location::Inbox,
                    Folder::Starred => message.starred && message.location != Location::Trash,
                    Folder::Sent => message.location == Location::Sent,
                    Folder::Drafts => message.location == Location::Drafts,
                    Folder::Archive => message.location == Location::Archive,
                    Folder::Trash => message.location == Location::Trash,
                    Folder::Other => message.location == Location::Other,
                })
                .filter(|message| {
                    query.is_empty()
                        || [
                            &message.from_name,
                            &message.from_email,
                            &message.to,
                            &message.subject,
                            &message.preview,
                            &message.body,
                        ]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&query))
                })
                .collect::<Vec<_>>()
        };
        messages.sort_by_key(|message| Reverse(message.received_at));
        messages
    }

    pub fn count(&self, folder: Folder) -> usize {
        self.messages
            .iter()
            .filter(|message| match folder {
                Folder::Inbox => message.location == Location::Inbox,
                Folder::Starred => message.starred && message.location != Location::Trash,
                Folder::Sent => message.location == Location::Sent,
                Folder::Drafts => message.location == Location::Drafts,
                Folder::Archive => message.location == Location::Archive,
                Folder::Trash => message.location == Location::Trash,
                Folder::Other => message.location == Location::Other,
            })
            .count()
    }

    pub fn unread_count(&self) -> usize {
        self.messages
            .iter()
            .filter(|message| message.location == Location::Inbox && message.unread)
            .count()
    }

    pub fn selected_message(&self) -> Option<&Message> {
        let id = self.selected_id.as_deref()?;
        self.messages.iter().find(|message| message.id == id)
    }

    pub fn open(&mut self, id: &str) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            message.unread = false;
        }
        self.selected_id = Some(id.to_string());
    }

    pub fn toggle_star(&mut self, id: &str) {
        let was_selected = self.selected_id.as_deref() == Some(id);
        let mut hides_selection = false;
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            message.starred = !message.starred;
            hides_selection = self.folder == Folder::Starred && was_selected && !message.starred;
        }
        if hides_selection {
            self.selected_id = None;
        }
    }

    pub fn toggle_read(&mut self, id: &str) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            message.unread = !message.unread;
        }
    }

    pub fn archive(&mut self, id: &str) {
        self.move_to(id, Location::Archive);
    }

    pub fn trash(&mut self, id: &str) {
        self.move_to(id, Location::Trash);
    }

    fn move_to(&mut self, id: &str, location: Location) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            message.location = location;
        }
        if self.selected_id.as_deref() == Some(id) {
            self.selected_id = None;
        }
    }

    pub fn save_draft(&mut self, draft: Draft) -> Result<String, String> {
        if let Some(draft_id) = draft.draft_id.as_deref() {
            if let Some(message) = self.messages.iter_mut().find(|message| {
                message.location == Location::Drafts && same_draft_id(&message.id, draft_id)
            }) {
                let id = message.id.clone();
                *message = message_from_draft(&id, Location::Drafts, &draft);
                return Ok(id);
            }
        }

        let id = self.next_local_id();
        let message = message_from_draft(&id, Location::Drafts, &draft);
        self.messages.push(message);
        Ok(id)
    }

    pub fn delete_draft(&mut self, id: &str) {
        let clear_selection = self.selected_id.as_deref().is_some_and(|selected| {
            selected == id
                || self.messages.iter().any(|message| {
                    message.location == Location::Drafts
                        && message.id == selected
                        && same_draft_id(&message.id, id)
                })
        });
        self.messages.retain(|message| {
            !(message.location == Location::Drafts && same_draft_id(&message.id, id))
        });
        if clear_selection {
            self.selected_id = None;
        }
    }

    pub fn send_local(&mut self, draft: Draft) -> Result<String, String> {
        draft.validate()?;
        let id = self.next_local_id();
        let message = message_from_draft(&id, Location::Sent, &draft);
        self.messages.push(message);
        Ok(id)
    }

    fn next_local_id(&mut self) -> String {
        loop {
            let id = format!("local-{}", self.next_id);
            self.next_id += 1;
            if !self.messages.iter().any(|message| message.id == id) {
                return id;
            }
        }
    }
}

fn same_draft_id(message_id: &str, requested: &str) -> bool {
    message_id == requested
        || message_id.strip_prefix("draft:") == Some(requested)
        || requested.strip_prefix("draft:") == Some(message_id)
}

fn message_from_draft(id: &str, location: Location, draft: &Draft) -> Message {
    let body = draft.body.clone();
    let subject = if draft.subject.trim().is_empty() {
        "(no subject)".to_string()
    } else {
        draft.subject.clone()
    };
    Message {
        id: id.to_string(),
        location,
        from_name: "Alex Morgan".to_string(),
        from_email: "alex@example.test".to_string(),
        to: draft.to.clone(),
        subject: subject.clone(),
        preview: body.lines().next().unwrap_or(&subject).to_string(),
        body,
        received_at: Utc::now(),
        unread: false,
        starred: false,
        attachments: Vec::new(),
        has_attachment: false,
        cc: draft.cc.clone(),
        body_html: String::new(),
        message_id: String::new(),
        in_reply_to: draft.in_reply_to.clone(),
        references: draft.references.clone(),
    }
}

fn demo_messages() -> Vec<Message> {
    let mut maya = Message::synthetic(
        "maya-week",
        Location::Inbox,
        "Maya Chen",
        "maya@example.test",
        "A calmer way to plan the week",
        "The revised itinerary is ready.\n\nI moved the design review to Thursday and left room for a quiet morning. I think this pace works better for the team.",
        12,
    );
    maya.starred = true;
    maya.has_attachment = true;
    maya.attachments = vec![Attachment {
        part_id: "0".to_string(),
        filename: "Weekend-itinerary.pdf".to_string(),
        mime: "application/pdf".to_string(),
        size: 15,
        data: Some(b"%PDF-1.4\n%%EOF\n".to_vec()),
    }];

    let mut linear = Message::synthetic(
        "linear-update",
        Location::Inbox,
        "Linear",
        "notifications@example.test",
        "12 issues moved into In Progress",
        "The product team has an update on the current cycle.",
        38,
    );
    linear.unread = true;

    let mut sofia = Message::synthetic(
        "sofia-lisbon",
        Location::Inbox,
        "Sofia Reyes",
        "sofia@example.test",
        "Weekend in Lisbon",
        "I found a little place near the water for Saturday. How does that sound?",
        64,
    );
    sofia.unread = false;
    sofia.starred = true;

    let mut chibi = Message::synthetic(
        "chibi-weekly",
        Location::Inbox,
        "Chibi Mail",
        "hello@example.test",
        "Your weekly reading list",
        "A small collection of essays and notes, picked for a slower afternoon.",
        90,
    );
    chibi.unread = false;

    let mut noah = Message::synthetic(
        "noah-review",
        Location::Inbox,
        "Noah Williams",
        "noah@example.test",
        "Re: Design review",
        "Thanks for the thoughtful feedback. I added the notes to the file.",
        180,
    );
    noah.unread = true;

    let mut figma = Message::synthetic(
        "figma-comments",
        Location::Inbox,
        "Figma",
        "team@example.test",
        "New comments on Onboarding flow",
        "Maya left two comments on the welcome screen.",
        300,
    );
    figma.unread = false;

    let mut sent = Message::synthetic(
        "sent-recap",
        Location::Sent,
        "Alex Morgan",
        "alex@example.test",
        "Re: A calmer way to plan the week",
        "That works for me. I will bring the revised notes to the review.",
        1_500,
    );
    sent.to = "maya@example.test".to_string();
    sent.unread = false;

    let mut draft = Message::synthetic(
        "draft-note",
        Location::Drafts,
        "Alex Morgan",
        "alex@example.test",
        "A note for later",
        "A thought to come back to after the weekend.",
        2_000,
    );
    draft.unread = false;

    let mut archived = Message::synthetic(
        "archive-edit",
        Location::Archive,
        "The Weekly Edit",
        "edit@example.test",
        "The Sunday edit",
        "Your archived reading list is ready.",
        4_000,
    );
    archived.unread = false;

    vec![
        maya, linear, sofia, chibi, noah, figma, sent, draft, archived,
    ]
}

#[cfg(test)]
mod tests {
    use super::{Draft, Folder, Location, Message, Workspace};
    use chrono::{TimeZone, Utc};

    fn message(id: &str, location: Location) -> Message {
        Message {
            id: id.to_string(),
            location,
            from_name: "Maya Chen".to_string(),
            from_email: "maya@example.test".to_string(),
            to: "alex@example.test".to_string(),
            subject: format!("Subject {id}"),
            preview: "A synthetic preview".to_string(),
            body: "A synthetic body with enough detail to read.".to_string(),
            received_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            unread: true,
            starred: false,
            attachments: Vec::new(),
            has_attachment: false,
            cc: String::new(),
            body_html: String::new(),
            message_id: String::new(),
            in_reply_to: String::new(),
            references: Vec::new(),
        }
    }

    fn workspace() -> Workspace {
        Workspace::with_messages(vec![
            message("one", Location::Inbox),
            message("two", Location::Inbox),
            message("three", Location::Sent),
            message("four", Location::Drafts),
            message("five", Location::Archive),
        ])
    }

    #[test]
    fn folder_and_case_insensitive_search_are_scoped() {
        let mut ws = workspace();
        ws.set_folder(Folder::Inbox);
        assert_eq!(ws.visible_messages().len(), 2);

        ws.search = "synthetic preview".to_string();
        assert_eq!(ws.visible_messages().len(), 2);
        ws.search = "subject two".to_string();
        let visible = ws.visible_messages();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "two");
    }

    #[test]
    fn opening_marks_read_and_star_is_reversible() {
        let mut ws = workspace();
        ws.open("one");
        assert!(!ws.messages[0].unread);
        assert_eq!(ws.selected_id.as_deref(), Some("one"));

        ws.toggle_star("one");
        assert!(ws.messages[0].starred);
        ws.set_folder(Folder::Starred);
        assert_eq!(ws.visible_messages().len(), 1);
        ws.toggle_star("one");
        assert!(ws.visible_messages().is_empty());
    }

    #[test]
    fn unstarring_hidden_selection_clears_reader() {
        let mut ws = workspace();
        ws.messages[0].starred = true;
        ws.set_folder(Folder::Starred);
        ws.open("one");
        assert!(ws.selected_id.is_some());

        ws.toggle_star("one");
        assert!(ws.selected_id.is_none());
    }

    #[test]
    fn archive_and_trash_move_messages_without_losing_them() {
        let mut ws = workspace();
        ws.archive("one");
        assert_eq!(ws.messages[0].location, Location::Archive);
        ws.trash("two");
        assert_eq!(ws.messages[1].location, Location::Trash);
        assert_eq!(ws.count(Folder::Archive), 2);
        assert_eq!(ws.count(Folder::Trash), 1);
    }

    #[test]
    fn local_send_validates_and_adds_to_sent() {
        let mut ws = workspace();
        let draft = Draft::new("person@example.test", "Hello", "A local demo");
        ws.send_local(draft).unwrap();
        assert!(ws
            .messages
            .iter()
            .any(|m| m.location == Location::Sent && m.subject == "Hello"));

        let invalid = Draft::new("", "", "");
        assert!(ws.send_local(invalid).is_err());
    }

    #[test]
    fn drafts_may_be_incomplete_but_are_stored_locally() {
        let mut ws = workspace();
        let before = ws.count(Folder::Drafts);
        ws.save_draft(Draft::new("", "", "")).unwrap();
        assert_eq!(ws.count(Folder::Drafts), before + 1);
    }

    #[test]
    fn demo_messages_use_reserved_synthetic_addresses() {
        let ws = Workspace::demo();
        assert!(!ws.messages.is_empty());
        for message in &ws.messages {
            assert!(
                message.from_email.ends_with(".test") || message.from_email.ends_with(".example")
            );
            assert!(message.to.ends_with(".test") || message.to.ends_with(".example"));
        }
    }

    #[test]
    fn live_search_bypasses_folder_and_text_filtering() {
        let mut ws = workspace();
        ws.set_folder(Folder::Inbox);
        ws.search = "no match".to_string();
        ws.live_search_active = true;
        assert_eq!(ws.visible_messages().len(), ws.messages.len());
        ws.set_folder(Folder::Sent);
        assert!(!ws.live_search_active);
    }

    #[test]
    fn saving_a_draft_updates_the_same_message() {
        let mut ws = workspace();
        let mut draft = Draft::new("person@example.test", "First", "Body");
        draft.draft_id = Some("four".to_string());
        let id = ws.save_draft(draft.clone()).unwrap();
        assert_eq!(id, "four");
        let mut updated = draft;
        updated.subject = "Updated".to_string();
        ws.save_draft(updated).unwrap();
        assert_eq!(ws.count(Folder::Drafts), 1);
        assert!(ws
            .messages
            .iter()
            .any(|message| message.subject == "Updated"));
    }
}
