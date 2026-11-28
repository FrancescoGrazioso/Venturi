use super::*;
use crate::dispatch::tests::{clip_file, error, import, ok, test_dir};
use crate::{AddSolidColorArgs, CreateTimelineArgs, InsertClipArgs, ToolCall};

/// A timeline with a 1 s clip (video + linked audio) at 0 and a solid
/// color after it; returns the timeline, the media clips and the solid.
fn setup(session: &mut Session) -> (String, Vec<String>, String) {
    let dir = test_dir("speed");
    let media = import(session, &[&clip_file(&dir, "a.mp4")])["media"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let timeline = ok(
        session,
        ToolCall::CreateTimeline(CreateTimelineArgs {
            name: "T".into(),
            from_media: Some(media.clone()),
            fps: None,
            resolution: None,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let inserted = ok(
        session,
        ToolCall::InsertClip(InsertClipArgs {
            timeline_id: timeline.clone(),
            if_revision: None,
            media_id: media,
            at: 0,
            source_in: None,
            source_out: None,
            video_track: None,
            audio_track: None,
            video: true,
            audio: true,
        }),
    );
    let clips = inserted["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect();
    let solid = ok(
        session,
        ToolCall::AddSolidColor(AddSolidColorArgs {
            timeline_id: timeline.clone(),
            if_revision: None,
            at: 40,
            duration: Some(10),
            track: None,
            color: None,
        }),
    )["clips"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    (timeline, clips, solid)
}

fn speed(timeline: &str, clips: Vec<String>, percent: f64) -> ToolCall {
    ToolCall::SetClipSpeed(SetClipSpeedArgs {
        timeline_id: timeline.into(),
        if_revision: None,
        clip_ids: clips,
        speed_percent: percent,
        fit: None,
        pitch_correction: None,
    })
}

#[test]
fn a_faster_clip_is_shorter_and_what_follows_moves_up() {
    let mut session = Session::default();
    let (timeline, clips, solid) = setup(&mut session);
    let result = ok(&mut session, speed(&timeline, clips, 200.0));
    for clip in result["clips"].as_array().unwrap() {
        assert_eq!(clip["length"], 15, "{clip}");
    }
    let tl = ids::timeline_id(&session.project, &timeline).unwrap();
    let solid = session.project.timelines[tl]
        .tracks
        .iter()
        .find_map(|t| t.clip(vv_core::ClipId(solid.parse().unwrap())))
        .unwrap();
    assert_eq!(solid.timeline_start, 25);
}

#[test]
fn half_a_linked_group_is_refused() {
    let mut session = Session::default();
    let (timeline, clips, _) = setup(&mut session);
    let message = error(
        &mut session,
        speed(&timeline, vec![clips[0].clone()], 150.0),
    );
    assert!(message.contains("unlink_clips"), "{message}");
}
