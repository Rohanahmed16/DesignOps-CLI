//! Fix and debug sessions.
//!
//! A **fix session** tracks a concrete problem to repair: the symptom, the
//! hypotheses tried, and the eventual fix. A **debug session** is more open
//! ended — it records observations while you narrow down where a bug lives.
//!
//! Sessions are in-memory for now (milestone 1 has no persistence layer yet),
//! but the API is shaped so a later milestone can serialize them.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// What kind of work a session is tracking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionKind {
    /// Repair a known problem (symptom → cause → fix).
    Fix,
    /// Investigate an unknown problem (observations → narrowed location).
    Debug,
}

impl fmt::Display for SessionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionKind::Fix => write!(f, "fix"),
            SessionKind::Debug => write!(f, "debug"),
        }
    }
}

/// Lifecycle of a session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionStatus {
    Open,
    /// A fix landed, or the debug session found its answer.
    Resolved,
    /// Abandoned without an answer.
    #[allow(dead_code)] // surfaced by later milestones' session UI
    Closed,
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionStatus::Open => write!(f, "open"),
            SessionStatus::Resolved => write!(f, "resolved"),
            SessionStatus::Closed => write!(f, "closed"),
        }
    }
}

/// One entry in a session's timeline.
#[derive(Clone, Debug)]
pub struct Entry {
    pub text: String,
    /// Unix seconds since the epoch.
    #[allow(dead_code)] // kept for the persistence layer in a later milestone
    pub at: u64,
}

/// A fix or debug session: a titled timeline of observations, hypotheses,
/// and outcomes.
#[derive(Clone, Debug)]
pub struct Session {
    pub id: u32,
    pub kind: SessionKind,
    pub title: String,
    pub status: SessionStatus,
    pub entries: Vec<Entry>,
    #[allow(dead_code)] // kept for the persistence layer in a later milestone
    pub created_at: u64,
}

impl Session {
    /// Record an observation, hypothesis, or result on the timeline.
    pub fn record(&mut self, text: impl Into<String>) {
        self.entries.push(Entry {
            text: text.into(),
            at: now(),
        });
    }

    /// Mark the session resolved and record the outcome.
    pub fn resolve(&mut self, outcome: impl Into<String>) {
        self.record(outcome);
        self.status = SessionStatus::Resolved;
    }

    /// Abandon the session, recording why.
    #[allow(dead_code)] // wired up when /close lands
    pub fn close(&mut self, reason: impl Into<String>) {
        self.record(reason);
        self.status = SessionStatus::Closed;
    }
}

/// Holds every session plus the currently active one.
#[derive(Default)]
pub struct SessionManager {
    sessions: Vec<Session>,
    active: Option<u32>,
    next_id: u32,
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a session; it becomes the active one.
    /// Starting while another session is open leaves the old one open but
    /// switches the active pointer (both remain listed).
    pub fn start(&mut self, kind: SessionKind, title: impl Into<String>) -> &Session {
        self.next_id += 1;
        let id = self.next_id;
        self.sessions.push(Session {
            id,
            kind,
            title: title.into(),
            status: SessionStatus::Open,
            entries: Vec::new(),
            created_at: now(),
        });
        self.active = Some(id);
        self.sessions.last().expect("just pushed")
    }

    /// The session new entries are filed under.
    pub fn active(&self) -> Option<&Session> {
        self.active
            .and_then(|id| self.sessions.iter().find(|s| s.id == id))
    }

    pub fn active_mut(&mut self) -> Option<&mut Session> {
        let id = self.active?;
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// Append to the active session; errors when none is running.
    pub fn record(&mut self, text: impl Into<String>) -> Result<&Session, SessionError> {
        let session = self.active_mut().ok_or(SessionError::NoActiveSession)?;
        session.record(text);
        Ok(session)
    }

    /// Resolve the active session with an outcome.
    pub fn resolve(&mut self, outcome: impl Into<String>) -> Result<&Session, SessionError> {
        let session = self.active_mut().ok_or(SessionError::NoActiveSession)?;
        session.resolve(outcome);
        Ok(session)
    }

    /// All sessions, oldest first.
    pub fn list(&self) -> &[Session] {
        &self.sessions
    }

    #[allow(dead_code)] // lookups by id arrive with the session switcher
    pub fn get(&self, id: u32) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SessionError {
    NoActiveSession,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::NoActiveSession => {
                write!(f, "no active session — start one with /fix or /debug")
            }
        }
    }
}

impl std::error::Error for SessionError {}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix_session_records_and_resolves() {
        let mut m = SessionManager::new();
        let s = m.start(SessionKind::Fix, "input box flickers on resize");
        assert_eq!(s.kind, SessionKind::Fix);
        assert_eq!(s.status, SessionStatus::Open);

        m.record("reproduced at 80x24").unwrap();
        m.record("redraw used stale cursor row").unwrap();
        let s = m.resolve("track cursor_row_from_top across resizes").unwrap();

        assert_eq!(s.status, SessionStatus::Resolved);
        assert_eq!(s.entries.len(), 3);
        assert!(s.entries[0].text.contains("reproduced"));
    }

    #[test]
    fn debug_session_is_tracked_separately() {
        let mut m = SessionManager::new();
        m.start(SessionKind::Fix, "first");
        m.start(SessionKind::Debug, "paste drops first char");

        assert_eq!(m.list().len(), 2);
        let active = m.active().unwrap();
        assert_eq!(active.kind, SessionKind::Debug);
        assert_eq!(m.list()[0].title, "first");
    }

    #[test]
    fn record_without_session_errors() {
        let mut m = SessionManager::new();
        assert!(matches!(
            m.record("note"),
            Err(SessionError::NoActiveSession)
        ));
        assert!(matches!(
            m.resolve("done"),
            Err(SessionError::NoActiveSession)
        ));
        assert!(m.active().is_none());
    }

    #[test]
    fn ids_are_unique_and_get_finds_them() {
        let mut m = SessionManager::new();
        m.start(SessionKind::Fix, "a");
        m.start(SessionKind::Debug, "b");
        m.start(SessionKind::Fix, "c");
        assert_eq!(m.list().len(), 3);
        assert_eq!(m.get(2).unwrap().title, "b");
        assert!(m.get(99).is_none());
    }
}
