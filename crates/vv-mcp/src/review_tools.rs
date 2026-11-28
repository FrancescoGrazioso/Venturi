//! The review: the user's comments on the timeline, the agent's replies,
//! and its annotations of what it did and why (see `vv_review`).

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use vv_core::{ClipId, ClipSource, FrameIdx, Id, Project, TimelineId};
use vv_review::{Anchor, Author, Kind, Position, Status};
use vv_session::Session;

use crate::ids;
use crate::{ToolError, ToolOutput, ToolResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    Open,
    Done,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusArg {
    Open,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KindArg {
    Change,
    Remove,
    Like,
    Idea,
    Question,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct GetReviewArgs {
    /// Only this timeline's comments and annotations.
    #[serde(default)]
    pub timeline_id: Option<String>,
    /// Default `all`.
    #[serde(default)]
    pub status: Option<StatusFilter>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct ReplyCommentArgs {
    pub comment_id: String,
    /// Your answer, shown under the comment in the user's Review panel:
    /// what you changed, or why you did not.
    #[serde(default)]
    pub text: Option<String>,
    /// `done` once the comment is addressed.
    #[serde(default)]
    pub status: Option<StatusArg>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct AddCommentArgs {
    pub timeline_id: String,
    pub text: String,
    /// Default `question`.
    #[serde(default)]
    pub kind: Option<KindArg>,
    /// Timeline frame; with neither this nor `clip_ids` the comment is on
    /// the whole timeline.
    #[serde(default)]
    pub at: Option<i64>,
    #[serde(default)]
    pub clip_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct AnnotateArgs {
    pub timeline_id: String,
    /// Short name of the moment, e.g. "Hook: tattoo close-up".
    pub title: String,
    /// What is seen or heard there.
    #[serde(default)]
    pub what: Option<String>,
    /// Why it was done this way.
    #[serde(default)]
    pub why: Option<String>,
    /// The clips it is about: the annotation follows them through edits.
    #[serde(default)]
    pub clip_ids: Option<Vec<String>>,
    /// A fixed range `[start, end)` instead of clips. With neither, the
    /// annotation is about the whole timeline.
    #[serde(default)]
    pub start: Option<i64>,
    #[serde(default)]
    pub end: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct DeleteAnnotationsArgs {
    pub annotation_ids: Vec<String>,
}

fn parse_id(id: &str, what: &str) -> Result<u64, ToolError> {
    id.trim()
        .parse()
        .map_err(|_| ToolError(format!("malformed {what} id \"{id}\"")))
}

fn kind(arg: KindArg) -> Kind {
    match arg {
        KindArg::Change => Kind::Change,
        KindArg::Remove => Kind::Remove,
        KindArg::Like => Kind::Like,
        KindArg::Idea => Kind::Idea,
        KindArg::Question => Kind::Question,
    }
}

fn status_id(status: Status) -> &'static str {
    match status {
        Status::Open => "open",
        Status::Done => "done",
    }
}

fn position_json(position: Position) -> Value {
    match position {
        Position::Whole => json!("whole_timeline"),
        Position::Gone => json!("gone"),
        Position::At { start, end } => json!({ "start": start, "end": end }),
    }
}

/// Sorts the whole timeline first, then by frame, the gone ones last.
fn position_key(position: Position) -> (u8, FrameIdx) {
    match position {
        Position::Whole => (0, 0),
        Position::At { start, .. } => (1, start),
        Position::Gone => (2, 0),
    }
}

fn anchor_json(anchor: &Anchor) -> Value {
    match anchor {
        Anchor::Timeline => json!({ "type": "timeline" }),
        Anchor::Frame { frame, clip, .. } => json!({
            "type": "frame",
            "made_at_frame": frame,
            "clip_id": clip.map(|c| c.to_string()),
        }),
        Anchor::Clips { clips } => json!({
            "type": "clips",
            "clip_ids": clips.iter().map(u64::to_string).collect::<Vec<_>>(),
        }),
        Anchor::Range { start, end } => json!({ "type": "range", "start": start, "end": end }),
    }
}

/// The clips at `frame`, video from the top track down, then audio: what
/// the user was looking at and hearing.
fn under_json(project: &Project, timeline: TimelineId, frame: FrameIdx) -> Value {
    let tl = &project.timelines[timeline];
    let is_video = |track: &usize| tl.tracks[*track].kind == vv_core::TrackKind::Video;
    let order = (0..tl.tracks.len())
        .rev()
        .filter(is_video)
        .chain((0..tl.tracks.len()).filter(|t| !is_video(t)));
    let under: Vec<Value> = order
        .flat_map(|track| {
            tl.tracks[track]
                .clips
                .iter()
                .filter(move |c| {
                    frame >= c.timeline_start && frame < c.timeline_start + c.timeline_len
                })
                .map(move |c| {
                    let media = match c.source {
                        ClipSource::Media(media) => project
                            .media_pool
                            .get(media)
                            .and_then(|m| m.path.file_name())
                            .map(|n| n.to_string_lossy().into_owned()),
                        ClipSource::Text => Some("title".into()),
                        ClipSource::SolidColor => Some("solid color".into()),
                        ClipSource::Adjustment => Some("adjustment clip".into()),
                    };
                    json!({
                        "track": tl.track_label(track),
                        "clip_id": c.id.0.to_string(),
                        "media": media,
                    })
                })
        })
        .collect();
    Value::Array(under)
}

pub(crate) fn get_review(session: &Session, args: GetReviewArgs) -> ToolResult {
    let only = args
        .timeline_id
        .as_deref()
        .map(|id| ids::timeline_id(&session.project, id))
        .transpose()?;
    let filter = args.status.unwrap_or(StatusFilter::All);
    let review = vv_review::open(session.path());
    let project = &session.project;
    let on_timeline = |timeline: u64| only.is_none_or(|t| t.raw() == timeline);

    let mut comments: Vec<(u64, (u8, FrameIdx), Value)> = review
        .comments
        .iter()
        .filter(|c| on_timeline(c.timeline))
        .filter(|c| match filter {
            StatusFilter::All => true,
            StatusFilter::Open => c.status == Status::Open,
            StatusFilter::Done => c.status == Status::Done,
        })
        .map(|c| {
            let position = vv_review::resolve(project, c.timeline, &c.anchor);
            let timeline = TimelineId::from_raw(c.timeline);
            let under = match (position, &c.anchor) {
                (Position::At { start, .. }, Anchor::Frame { .. }) => {
                    under_json(project, timeline, start)
                }
                _ => Value::Null,
            };
            let thread: Vec<Value> = c
                .thread
                .iter()
                .map(|m| {
                    json!({
                        "author": match m.author { Author::User => "user", Author::Agent => "agent" },
                        "text": m.text,
                    })
                })
                .collect();
            let value = json!({
                "id": c.id.to_string(),
                "timeline_id": c.timeline.to_string(),
                "kind": c.kind.id(),
                "status": status_id(c.status),
                "position": position_json(position),
                "anchor": anchor_json(&c.anchor),
                "under": under,
                "thread": thread,
            });
            (c.timeline, position_key(position), value)
        })
        .collect();
    comments.sort_by_key(|(timeline, key, _)| (*timeline, *key));

    let mut annotations: Vec<(u64, (u8, FrameIdx), Value)> = review
        .annotations
        .iter()
        .filter(|a| on_timeline(a.timeline))
        .map(|a| {
            let position = vv_review::resolve(project, a.timeline, &a.anchor);
            let value = json!({
                "id": a.id.to_string(),
                "timeline_id": a.timeline.to_string(),
                "title": a.title,
                "what": a.what,
                "why": a.why,
                "position": position_json(position),
                "anchor": anchor_json(&a.anchor),
            });
            (a.timeline, position_key(position), value)
        })
        .collect();
    annotations.sort_by_key(|(timeline, key, _)| (*timeline, *key));

    let open = review
        .comments
        .iter()
        .filter(|c| on_timeline(c.timeline) && c.status == Status::Open)
        .count();
    Ok(ToolOutput::json(json!({
        "file": session.path().map(vv_review::sidecar_path),
        "open_comments": open,
        "comments": comments.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
        "annotations": annotations.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
        "error": review.error(),
    })))
}

pub(crate) fn reply_comment(session: &Session, args: ReplyCommentArgs) -> ToolResult {
    let id = parse_id(&args.comment_id, "comment")?;
    if args.text.as_deref().is_none_or(|t| t.trim().is_empty()) && args.status.is_none() {
        return Err(ToolError("give `text`, `status` or both".into()));
    }
    let status = args.status.map(|s| match s {
        StatusArg::Open => Status::Open,
        StatusArg::Done => Status::Done,
    });
    let mut review = vv_review::open(session.path());
    if !review.reply(id, Author::Agent, args.text, status) {
        return Err(ToolError(format!("no comment \"{}\"", args.comment_id)));
    }
    let status = review
        .comments
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.status);
    Ok(ToolOutput::json(json!({
        "comment_id": id.to_string(),
        "status": status.map(status_id),
    })))
}

fn clip_ids(
    project: &Project,
    timeline: TimelineId,
    ids: &[String],
) -> Result<Vec<ClipId>, ToolError> {
    Ok(ids::clip_refs(project, timeline, ids)?
        .into_iter()
        .map(|(_, id)| id)
        .collect())
}

pub(crate) fn add_comment(session: &Session, args: AddCommentArgs) -> ToolResult {
    let project = &session.project;
    let timeline = ids::timeline_id(project, &args.timeline_id)?;
    if args.text.trim().is_empty() {
        return Err(ToolError("empty `text`".into()));
    }
    let anchor = match (args.at, &args.clip_ids) {
        (Some(_), Some(_)) => return Err(ToolError("give `at` or `clip_ids`, not both".into())),
        (Some(frame), None) => vv_review::frame_anchor(project, timeline, frame),
        (None, Some(ids)) => vv_review::clip_anchor(clip_ids(project, timeline, ids)?),
        (None, None) => Anchor::Timeline,
    };
    let kind = args.kind.map_or(Kind::Question, kind);
    let id = vv_review::open(session.path()).add_comment(
        timeline.raw(),
        anchor,
        kind,
        args.text,
        Author::Agent,
    );
    Ok(ToolOutput::json(json!({ "comment_id": id.to_string() })))
}

pub(crate) fn annotate(session: &Session, args: AnnotateArgs) -> ToolResult {
    let project = &session.project;
    let timeline = ids::timeline_id(project, &args.timeline_id)?;
    if args.title.trim().is_empty() {
        return Err(ToolError("empty `title`".into()));
    }
    let anchor = match (&args.clip_ids, args.start, args.end) {
        (Some(ids), None, None) => vv_review::clip_anchor(clip_ids(project, timeline, ids)?),
        (None, Some(start), Some(end)) if start < end => Anchor::Range { start, end },
        (None, Some(_), Some(_)) => return Err(ToolError("`start` must be before `end`".into())),
        (None, None, None) => Anchor::Timeline,
        _ => {
            return Err(ToolError(
                "give `clip_ids`, or `start` and `end`, or neither for the whole timeline".into(),
            ));
        }
    };
    let id = vv_review::open(session.path()).annotate(
        timeline.raw(),
        anchor,
        args.title,
        args.what.unwrap_or_default(),
        args.why.unwrap_or_default(),
    );
    Ok(ToolOutput::json(json!({ "annotation_id": id.to_string() })))
}

pub(crate) fn delete_annotations(session: &Session, args: DeleteAnnotationsArgs) -> ToolResult {
    let ids = args
        .annotation_ids
        .iter()
        .map(|id| parse_id(id, "annotation"))
        .collect::<Result<Vec<_>, _>>()?;
    let deleted = vv_review::open(session.path()).delete_annotations(&ids);
    Ok(ToolOutput::json(json!({ "deleted": deleted })))
}

#[cfg(test)]
#[path = "tests/review_tools.rs"]
mod tests;
