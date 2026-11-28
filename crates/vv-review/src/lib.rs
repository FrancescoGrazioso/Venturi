//! The review of a project: the user's comments on its timelines, the
//! agent's replies, and the agent's annotations of what it did and why.
//!
//! Kept in `<project file>.review.json` next to the project, not in the
//! project itself: comments are a conversation, outside undo, and the
//! project format stays upstream's. One review per process, like the
//! project: the editor and the MCP tools share it through `open`.

mod model;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

pub use model::*;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub annotations: Vec<Annotation>,
}

impl Review {
    fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn is_empty(&self) -> bool {
        self.comments.is_empty() && self.annotations.is_empty()
    }

    pub fn add_comment(
        &mut self,
        timeline: u64,
        anchor: Anchor,
        kind: Kind,
        text: String,
        author: Author,
    ) -> u64 {
        let id = self.alloc_id();
        self.comments.push(Comment {
            id,
            timeline,
            anchor,
            kind,
            status: Status::Open,
            thread: vec![message(author, text)],
        });
        id
    }

    pub fn comment_mut(&mut self, id: u64) -> Option<&mut Comment> {
        self.comments.iter_mut().find(|c| c.id == id)
    }

    /// A reply from the user reopens the comment: it needs another look.
    pub fn reply(
        &mut self,
        id: u64,
        author: Author,
        text: Option<String>,
        status: Option<Status>,
    ) -> bool {
        let Some(comment) = self.comment_mut(id) else {
            return false;
        };
        if let Some(text) = text.filter(|t| !t.trim().is_empty()) {
            comment.thread.push(message(author, text));
            if author == Author::User {
                comment.status = Status::Open;
            }
        }
        if let Some(status) = status {
            comment.status = status;
        }
        true
    }

    /// Editing the comment's text reopens it, as in video-review.
    pub fn edit_comment(&mut self, id: u64, kind: Kind, text: String) -> bool {
        let Some(comment) = self.comment_mut(id) else {
            return false;
        };
        comment.kind = kind;
        if let Some(first) = comment.thread.first_mut() {
            first.text = text;
        }
        comment.status = Status::Open;
        true
    }

    pub fn delete_comment(&mut self, id: u64) -> bool {
        let before = self.comments.len();
        self.comments.retain(|c| c.id != id);
        self.comments.len() != before
    }

    pub fn annotate(
        &mut self,
        timeline: u64,
        anchor: Anchor,
        title: String,
        what: String,
        why: String,
    ) -> u64 {
        let id = self.alloc_id();
        self.annotations.push(Annotation {
            id,
            timeline,
            anchor,
            title,
            what,
            why,
        });
        id
    }

    pub fn delete_annotations(&mut self, ids: &[u64]) -> usize {
        let before = self.annotations.len();
        self.annotations.retain(|a| !ids.contains(&a.id));
        before - self.annotations.len()
    }
}

fn message(author: Author, text: String) -> Message {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Message { author, text, at }
}

/// `<project file>.review.json`.
pub fn sidecar_path(project: &Path) -> PathBuf {
    let mut name = project.as_os_str().to_owned();
    name.push(".review.json");
    PathBuf::from(name)
}

pub fn load(project: &Path) -> std::io::Result<Review> {
    match std::fs::read_to_string(sidecar_path(project)) {
        Ok(text) => serde_json::from_str(&text).map_err(std::io::Error::other),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Review::default()),
        Err(e) => Err(e),
    }
}

pub fn save(project: &Path, review: &Review) -> std::io::Result<()> {
    let path = sidecar_path(project);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let text = serde_json::to_string_pretty(review).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, text + "\n")?;
    std::fs::rename(&tmp, &path)
}

#[derive(Default)]
struct Store {
    project: Option<PathBuf>,
    review: Review,
    /// The review as last loaded or saved, to save only on change.
    saved: Review,
    error: Option<String>,
    generation: u64,
}

impl Store {
    /// Follows the project the session has open. A project saved for the
    /// first time keeps the review made while it had no file.
    fn follow(&mut self, project: Option<&Path>) {
        if self.project.as_deref() == project {
            return;
        }
        let adopt = self.project.is_none() && project.is_some() && !self.review.is_empty();
        self.project = project.map(Path::to_path_buf);
        self.generation += 1;
        if adopt {
            self.saved = Review::default();
            return;
        }
        let loaded = match project {
            Some(path) => load(path),
            None => Ok(Review::default()),
        };
        self.error = loaded.as_ref().err().map(|e| e.to_string());
        self.review = loaded.unwrap_or_default();
        self.saved = self.review.clone();
    }

    fn persist(&mut self) {
        if self.review == self.saved {
            return;
        }
        self.generation += 1;
        let Some(project) = &self.project else {
            return;
        };
        match save(project, &self.review) {
            Ok(()) => {
                self.saved = self.review.clone();
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// The review of `project` (`None`: a project without a file yet), saved
/// next to it when the guard drops if it changed.
pub fn open(project: Option<&Path>) -> ReviewGuard {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(Store::default).follow(project);
    ReviewGuard(guard)
}

/// The review of the project `open` last followed, without following
/// another: for views that do not know the project's file.
pub fn current() -> ReviewGuard {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(Store::default);
    ReviewGuard(guard)
}

pub struct ReviewGuard(MutexGuard<'static, Option<Store>>);

impl ReviewGuard {
    fn store(&self) -> &Store {
        self.0.as_ref().expect("set by open")
    }

    /// The last error reading or writing the review file.
    pub fn error(&self) -> Option<&str> {
        self.store().error.as_deref()
    }

    /// Changes whenever the review does: lets a UI cache what it derives.
    pub fn generation(&self) -> u64 {
        self.store().generation
    }
}

impl std::ops::Deref for ReviewGuard {
    type Target = Review;
    fn deref(&self) -> &Review {
        &self.store().review
    }
}

impl std::ops::DerefMut for ReviewGuard {
    fn deref_mut(&mut self) -> &mut Review {
        &mut self.0.as_mut().expect("set by open").review
    }
}

impl Drop for ReviewGuard {
    fn drop(&mut self) {
        if let Some(store) = self.0.as_mut() {
            store.persist();
        }
    }
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
