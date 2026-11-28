//! Comments and annotations, and where they are on the timeline now.

use serde::{Deserialize, Serialize};
use vv_core::{Clip, ClipId, ClipSource, FrameIdx, Id, MediaId, Project, TimelineId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Change,
    Remove,
    Like,
    Idea,
    Question,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Change,
        Kind::Remove,
        Kind::Like,
        Kind::Idea,
        Kind::Question,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Change => "change",
            Kind::Remove => "remove",
            Kind::Like => "like",
            Kind::Idea => "idea",
            Kind::Question => "question",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Open,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    User,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub author: Author,
    pub text: String,
    /// Unix seconds.
    pub at: u64,
}

/// The source material under a frame, to find that frame again after the
/// timeline is cut and moved around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Material {
    pub media: u64,
    pub source_frame: FrameIdx,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Anchor {
    /// The whole timeline.
    Timeline,
    /// A frame, followed through edits by the clip and the material that
    /// were under it.
    Frame {
        frame: FrameIdx,
        #[serde(default)]
        clip: Option<u64>,
        /// From the clip's start: follows a clip without material (a
        /// title, a solid color).
        #[serde(default)]
        offset: FrameIdx,
        #[serde(default)]
        material: Option<Material>,
    },
    /// Wherever these clips are.
    Clips { clips: Vec<u64> },
    /// A fixed range, not followed through edits.
    Range { start: FrameIdx, end: FrameIdx },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub timeline: u64,
    pub anchor: Anchor,
    pub kind: Kind,
    pub status: Status,
    /// The comment first, then the replies.
    pub thread: Vec<Message>,
}

impl Comment {
    pub fn text(&self) -> &str {
        self.thread.first().map_or("", |m| m.text.as_str())
    }
}

/// What the agent did somewhere on the timeline, and why: the "moments" the
/// user reviews.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub timeline: u64,
    pub anchor: Anchor,
    pub title: String,
    #[serde(default)]
    pub what: String,
    #[serde(default)]
    pub why: String,
}

/// Where an anchor is on the current timeline. Ranges are `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Whole,
    At {
        start: FrameIdx,
        end: FrameIdx,
    },
    /// Its clips or material are no longer on the timeline.
    Gone,
}

impl Position {
    pub fn start(self) -> Option<FrameIdx> {
        match self {
            Position::At { start, .. } => Some(start),
            _ => None,
        }
    }

    pub fn contains(self, frame: FrameIdx) -> bool {
        match self {
            Position::At { start, end } => frame >= start && frame < end.max(start + 1),
            _ => false,
        }
    }
}

fn clip_end(clip: &Clip) -> FrameIdx {
    clip.timeline_start + clip.timeline_len
}

fn clips(project: &Project, timeline: TimelineId) -> impl Iterator<Item = &Clip> {
    project
        .timelines
        .get(timeline)
        .into_iter()
        .flat_map(|t| t.tracks.iter().flat_map(|track| track.clips.iter()))
}

pub fn resolve(project: &Project, timeline: u64, anchor: &Anchor) -> Position {
    let timeline = TimelineId::from_raw(timeline);
    if !project.timelines.contains_key(timeline) {
        return Position::Gone;
    }
    match anchor {
        Anchor::Timeline => Position::Whole,
        Anchor::Range { start, end } => Position::At {
            start: *start,
            end: *end,
        },
        Anchor::Clips { clips: ids } => {
            let (start, end) = clips(project, timeline)
                .filter(|c| ids.contains(&c.id.0))
                .fold((FrameIdx::MAX, FrameIdx::MIN), |(s, e), c| {
                    (s.min(c.timeline_start), e.max(clip_end(c)))
                });
            if start > end {
                Position::Gone
            } else {
                Position::At { start, end }
            }
        }
        Anchor::Frame {
            frame,
            clip,
            offset,
            material,
        } => {
            let at = |frame| Position::At {
                start: frame,
                end: frame + 1,
            };
            if let Some(material) = material {
                let media = MediaId::from_raw(material.media);
                let found: Vec<&Clip> = clips(project, timeline)
                    .filter(|c| {
                        matches!(c.source, ClipSource::Media(m) if m == media)
                            && c.freeze.is_none()
                            && {
                                let t = c.timeline_frame_at(material.source_frame);
                                t >= c.timeline_start && t < clip_end(c)
                            }
                    })
                    .collect();
                // The same clip first: the material may be used twice.
                return found
                    .iter()
                    .find(|c| Some(c.id.0) == *clip)
                    .or(found.first())
                    .map_or(Position::Gone, |c| {
                        at(c.timeline_frame_at(material.source_frame))
                    });
            }
            match clip {
                Some(id) => clips(project, timeline)
                    .find(|c| c.id.0 == *id)
                    .map_or(Position::Gone, |c| at(c.timeline_start + offset)),
                None => at(*frame),
            }
        }
    }
}

/// The anchor of a comment made at `frame`: the topmost video clip there,
/// else an audio one, gives the material to follow.
pub fn frame_anchor(project: &Project, timeline: TimelineId, frame: FrameIdx) -> Anchor {
    let Some(tl) = project.timelines.get(timeline) else {
        return Anchor::Frame {
            frame,
            clip: None,
            offset: 0,
            material: None,
        };
    };
    let under = |video: bool| {
        tl.tracks
            .iter()
            .rev()
            .filter(|t| (t.kind == vv_core::TrackKind::Video) == video && !t.muted)
            .flat_map(|t| t.clips.iter())
            .find(|c| !c.disabled && frame >= c.timeline_start && frame < clip_end(c))
    };
    let clip = under(true).or_else(|| under(false));
    let material = clip.and_then(|c| match c.source {
        ClipSource::Media(media) if c.freeze.is_none() => Some(Material {
            media: media.raw(),
            source_frame: c.source_frame_at(frame),
        }),
        _ => None,
    });
    Anchor::Frame {
        frame,
        clip: clip.map(|c| c.id.0),
        offset: clip.map_or(0, |c| frame - c.timeline_start),
        material,
    }
}

pub fn clip_anchor(clips: impl IntoIterator<Item = ClipId>) -> Anchor {
    let mut ids: Vec<u64> = clips.into_iter().map(|c| c.0).collect();
    ids.sort_unstable();
    ids.dedup();
    Anchor::Clips { clips: ids }
}

#[cfg(test)]
#[path = "tests/model.rs"]
mod tests;
