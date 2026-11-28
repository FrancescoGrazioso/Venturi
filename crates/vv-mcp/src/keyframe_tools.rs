//! `set_keyframes` (this fork): animates a clip's transform, e.g. to make an
//! overlay follow something tracked frame by frame. A child of `edit_tools`
//! for its validation and undo helpers.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use vv_core::{CommandLabel, Interpolation, Keyframed, SetClipValue, TransformParam};
use vv_session::Session;

use super::{clips_json, ensure_unlocked, fail, one_step};
use crate::ids;
use crate::tools::ToolResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyframeParam {
    PositionX,
    PositionY,
    ScaleX,
    ScaleY,
    Rotation,
    Opacity,
    AnchorX,
    AnchorY,
}

impl KeyframeParam {
    fn transform(self) -> TransformParam {
        match self {
            KeyframeParam::PositionX => TransformParam::PositionX,
            KeyframeParam::PositionY => TransformParam::PositionY,
            KeyframeParam::ScaleX => TransformParam::ZoomX,
            KeyframeParam::ScaleY => TransformParam::ZoomY,
            KeyframeParam::Rotation => TransformParam::Rotation,
            KeyframeParam::Opacity => TransformParam::Opacity,
            KeyframeParam::AnchorX => TransformParam::AnchorX,
            KeyframeParam::AnchorY => TransformParam::AnchorY,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyframeEase {
    Linear,
    EaseInOut,
    Hold,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct KeyframeCurve {
    pub param: KeyframeParam,
    /// `[timeline frame, value]` pairs, frames inside the clip. Units as in
    /// set_clip_properties: position and anchor in timeline pixels from the
    /// center (Y up), scale 1 = original, rotation in degrees clockwise,
    /// opacity 0-100. Empty: removes the keyframes, the static value stays.
    pub keys: Vec<(i64, f32)>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
pub struct SetKeyframesArgs {
    pub timeline_id: String,
    /// The timeline's `revision` from your last read: the call is refused
    /// if the timeline changed since (e.g. the user edited it meanwhile).
    #[serde(default)]
    pub if_revision: Option<String>,
    pub clip_id: String,
    /// Each replaces all the keyframes of its parameter.
    pub curves: Vec<KeyframeCurve>,
    /// Between keys. Default `linear`.
    #[serde(default)]
    pub ease: Option<KeyframeEase>,
}

pub(crate) fn set_keyframes(session: &mut Session, args: SetKeyframesArgs) -> ToolResult {
    let project = &session.project;
    let timeline = ids::timeline_id(project, &args.timeline_id)?;
    ids::check_revision(session, timeline, args.if_revision.as_deref())?;
    let (track, id) = ids::clip_ref(project, timeline, &args.clip_id)?;
    ensure_unlocked(project, timeline, track)?;
    let clip = project.timelines[timeline]
        .clip(track, id)
        .expect("found above");
    let interpolation = match args.ease.unwrap_or(KeyframeEase::Linear) {
        KeyframeEase::Linear => Interpolation::Linear,
        KeyframeEase::EaseInOut => Interpolation::EaseInOut,
        KeyframeEase::Hold => Interpolation::Hold,
    };
    let end = clip.timeline_start + clip.timeline_len;
    let mut tracks = Vec::new();
    for curve in &args.curves {
        let param = curve.param.transform();
        let mut keyed = Keyframed::constant(clip.effects.transform.track(param).default);
        for &(frame, value) in &curve.keys {
            if !(clip.timeline_start..end).contains(&frame) {
                return fail(format!(
                    "frame {frame} is outside clip {} ({}..{})",
                    id.0, clip.timeline_start, end
                ));
            }
            if !value.is_finite() {
                return fail(format!(
                    "{:?} at frame {frame} is not a number",
                    curve.param
                ));
            }
            // Keyframes live in the clip's source frames, like the UI's.
            keyed.upsert(clip.source_frame_at(frame), value, interpolation);
        }
        tracks.push((param, keyed));
    }
    let count: usize = args.curves.iter().map(|c| c.keys.len()).sum();
    one_step(session, timeline, Some(CommandLabel::Transform), |s| {
        for (param, keyed) in tracks {
            s.history.do_command(
                &mut s.project,
                Box::new(SetClipValue::new(
                    timeline,
                    track,
                    id,
                    CommandLabel::Transform,
                    keyed,
                    move |c| c.effects.transform.track_mut(param),
                )),
            );
        }
        Ok(json!({
            "clips": clips_json(&s.project, timeline, &[(track, id)]),
            "keyframes": count,
        }))
    })
}

#[cfg(test)]
#[path = "tests/keyframe_tools.rs"]
mod tests;
