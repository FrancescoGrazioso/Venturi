//! `set_keyframes` (this fork): animates a clip's transform and exposure,
//! e.g. to make an overlay follow something tracked frame by frame. A child of `edit_tools`
//! for its validation and undo helpers.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use vv_core::{
    ClipFilter, ClipSource, CommandLabel, FilterKind, Interpolation, Keyframed, Rational,
    SetClipSpeed, SetClipValue, SpeedFit, TransformParam,
};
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
    /// The clip's Exposure filter, added if missing.
    Exposure,
}

impl KeyframeParam {
    fn transform(self) -> Option<TransformParam> {
        Some(match self {
            KeyframeParam::PositionX => TransformParam::PositionX,
            KeyframeParam::PositionY => TransformParam::PositionY,
            KeyframeParam::ScaleX => TransformParam::ZoomX,
            KeyframeParam::ScaleY => TransformParam::ZoomY,
            KeyframeParam::Rotation => TransformParam::Rotation,
            KeyframeParam::Opacity => TransformParam::Opacity,
            KeyframeParam::AnchorX => TransformParam::AnchorX,
            KeyframeParam::AnchorY => TransformParam::AnchorY,
            KeyframeParam::Exposure => return None,
        })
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
    /// opacity 0-100, exposure in stops (applied in linear light: a factor
    /// `k` on the displayed values is `2.2 * log2(k)` stops). Empty: removes
    /// the keyframes, the static value stays.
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
    // A still runs at IMAGE_FPS, so its keyframes would land on every few
    // timeline frames only. The speed giving one source frame per timeline
    // frame changes nothing visible on a still: it is set first.
    let respeed = match clip.source {
        ClipSource::Media(media) => project
            .media_pool
            .get(media)
            .filter(|item| item.meta.is_image())
            .map(|item| Rational::conform_rate(project.timelines[timeline].fps, item.meta.fps))
            .filter(|_| clip.rate() != Rational::one()),
        _ => None,
    };
    let to_source = |frame| match respeed {
        Some(_) => frame - clip.timeline_start + clip.source_in(),
        None => clip.source_frame_at(frame),
    };
    let exposure_filter = clip
        .effects
        .filters
        .iter()
        .position(|f| f.kind == FilterKind::Exposure);
    let mut tracks = Vec::new();
    let mut exposure = None;
    for curve in &args.curves {
        let default = match curve.param.transform() {
            Some(param) => clip.effects.transform.track(param).default,
            None => exposure_filter.map_or(0.0, |i| clip.effects.filters[i].amount.default),
        };
        let mut keyed = Keyframed::constant(default);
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
            keyed.upsert(to_source(frame), value, interpolation);
        }
        match curve.param.transform() {
            Some(param) => tracks.push((param, keyed)),
            None => exposure = Some(keyed),
        }
    }
    let remap = |old: &Keyframed<f32>| {
        let mut keyed = Keyframed::constant(old.default);
        for (source, value, interpolation) in old.keyframes() {
            keyed.upsert(
                to_source(clip.timeline_frame_at(*source)),
                *value,
                *interpolation,
            );
        }
        keyed
    };
    if respeed.is_some() {
        // The other parameters' keyframes keep their timeline frames.
        for &param in TransformParam::ALL.iter() {
            let old = clip.effects.transform.track(param);
            if old.is_constant() || tracks.iter().any(|(p, _)| *p == param) {
                continue;
            }
            tracks.push((param, remap(old)));
        }
    }
    let filters = (exposure.is_some() || respeed.is_some()).then(|| {
        let mut filters = clip.effects.filters.clone();
        if respeed.is_some() {
            for filter in &mut filters {
                filter.amount = remap(&filter.amount);
            }
        }
        if let Some(keyed) = exposure {
            let i = exposure_filter.unwrap_or_else(|| {
                filters.push(ClipFilter::new(FilterKind::Exposure));
                filters.len() - 1
            });
            filters[i].amount = keyed;
        }
        filters
    });
    let pitch_correction = clip.pitch_correction;
    let count: usize = args.curves.iter().map(|c| c.keys.len()).sum();
    one_step(session, timeline, Some(CommandLabel::Transform), |s| {
        if let Some(speed) = respeed {
            s.history.do_command(
                &mut s.project,
                Box::new(SetClipSpeed::new(
                    timeline,
                    vec![(track, id)],
                    speed,
                    pitch_correction,
                    SpeedFit::KeepLength,
                )),
            );
        }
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
        if let Some(filters) = filters {
            s.history.do_command(
                &mut s.project,
                Box::new(SetClipValue::new(
                    timeline,
                    track,
                    id,
                    CommandLabel::Transform,
                    filters,
                    |c| &mut c.effects.filters,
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
