use super::*;
use crate::dispatch::tests::{create, error, ok};
use crate::{AddSolidColorArgs, ToolCall};
use vv_core::{ClipId, TimelineId};

fn setup(session: &mut Session) -> (String, String) {
    let timeline = ok(session, ToolCall::CreateTimeline(create("T")))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let clip = ok(
        session,
        ToolCall::AddSolidColor(AddSolidColorArgs {
            timeline_id: timeline.clone(),
            if_revision: None,
            at: 10,
            duration: Some(20),
            track: None,
            color: None,
        }),
    )["clips"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (timeline, clip)
}

fn keys(param: KeyframeParam, keys: Vec<(i64, f32)>) -> KeyframeCurve {
    KeyframeCurve { param, keys }
}

#[test]
fn keyframes_animate_the_clip_in_one_undo_step() {
    let mut session = Session::default();
    let (timeline, clip) = setup(&mut session);
    let before = session.history.position();
    ok(
        &mut session,
        ToolCall::SetKeyframes(SetKeyframesArgs {
            timeline_id: timeline.clone(),
            if_revision: None,
            clip_id: clip.clone(),
            curves: vec![
                keys(KeyframeParam::PositionX, vec![(10, 0.0), (20, 100.0)]),
                keys(KeyframeParam::Rotation, vec![(15, 30.0)]),
            ],
            ease: None,
        }),
    );
    assert_eq!(session.history.position(), before + 1);
    let tl = ids::timeline_id(&session.project, &timeline).unwrap();
    let c = session.project.timelines[tl]
        .tracks
        .iter()
        .find_map(|t| t.clip(ClipId(clip.parse().unwrap())))
        .unwrap();
    let at = |frame| c.effects.transform.value_at(c.source_frame_at(frame));
    assert_eq!(at(15).position[0], 50.0);
    assert_eq!(at(25).position[0], 100.0);
    assert_eq!(at(12).rotation, 30.0);
    let _: TimelineId = tl;
}

#[test]
fn frames_outside_the_clip_are_refused() {
    let mut session = Session::default();
    let (timeline, clip) = setup(&mut session);
    let message = error(
        &mut session,
        ToolCall::SetKeyframes(SetKeyframesArgs {
            timeline_id: timeline,
            if_revision: None,
            clip_id: clip,
            curves: vec![keys(KeyframeParam::Opacity, vec![(40, 50.0)])],
            ease: None,
        }),
    );
    assert!(message.contains("outside"), "{message}");
}
