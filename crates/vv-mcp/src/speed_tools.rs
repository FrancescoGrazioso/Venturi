//! `set_clip_speed` (this fork): constant speed of media clips. A child of
//! `edit_tools` for its validation and undo helpers.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use vv_core::{ClipSource, CommandLabel, Rational, SetClipSpeed, SpeedFit};
use vv_session::Session;

use super::{clips_json, ensure_unlocked, fail, one_step};
use crate::ids;
use crate::tools::ToolResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpeedFitArg {
    /// The length follows the speed and what comes after the clips moves
    /// with them, on every unlocked track.
    Ripple,
    /// The clips keep their length and show more or less of the source.
    KeepLength,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct SetClipSpeedArgs {
    pub timeline_id: String,
    /// The timeline's `revision` from your last read: the call is refused
    /// if the timeline changed since (e.g. the user edited it meanwhile).
    #[serde(default)]
    pub if_revision: Option<String>,
    /// Media clips. A linked group goes whole: to change the speed of the
    /// video and not of its audio, `unlink_clips` first.
    pub clip_ids: Vec<String>,
    /// 100 = normal, 150 = 50% faster, 50 = half speed. 1 to 10000.
    pub speed_percent: f64,
    /// Default `ripple`.
    #[serde(default)]
    pub fit: Option<SpeedFitArg>,
    /// Audio keeps its pitch. Default true.
    #[serde(default)]
    pub pitch_correction: Option<bool>,
}

pub(crate) fn set_clip_speed(session: &mut Session, args: SetClipSpeedArgs) -> ToolResult {
    let project = &session.project;
    let timeline = ids::timeline_id(project, &args.timeline_id)?;
    ids::check_revision(session, timeline, args.if_revision.as_deref())?;
    if !(1.0..=10_000.0).contains(&args.speed_percent) {
        return fail("speed_percent goes from 1 to 10000");
    }
    let refs = ids::clip_refs(project, timeline, &args.clip_ids)?;
    let tl = &project.timelines[timeline];
    for &(track, id) in &refs {
        ensure_unlocked(project, timeline, track)?;
        let clip = tl.clip(track, id).expect("found above");
        if !matches!(clip.source, ClipSource::Media(_)) {
            return fail(format!("clip {} is not a media clip", id.0));
        }
        if let Some(group) = clip.linked_group {
            let missing: Vec<String> = tl
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .filter(|c| c.linked_group == Some(group))
                .filter(|c| !refs.iter().any(|(_, r)| *r == c.id))
                .map(|c| c.id.0.to_string())
                .collect();
            if !missing.is_empty() {
                return fail(format!(
                    "clip {} is linked to {}: pass the whole group, or unlink_clips first",
                    id.0,
                    missing.join(", ")
                ));
            }
        }
    }
    let fit = match args.fit.unwrap_or(SpeedFitArg::Ripple) {
        SpeedFitArg::Ripple => SpeedFit::Ripple,
        SpeedFitArg::KeepLength => SpeedFit::KeepLength,
    };
    let speed = Rational::from_percent(args.speed_percent);
    let pitch = args.pitch_correction.unwrap_or(true);
    one_step(session, timeline, Some(CommandLabel::ClipSpeed), |s| {
        s.history.do_command(
            &mut s.project,
            Box::new(SetClipSpeed::new(timeline, refs.clone(), speed, pitch, fit)),
        );
        Ok(json!({ "clips": clips_json(&s.project, timeline, &refs) }))
    })
}

#[cfg(test)]
#[path = "tests/speed_tools.rs"]
mod tests;
