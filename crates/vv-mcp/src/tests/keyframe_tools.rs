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

/// A 4x4 PNG still.
fn still(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("still.png");
    let file = std::fs::File::create(&path).unwrap();
    let mut encoder = png::Encoder::new(file, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255; 4 * 4 * 4]).unwrap();
    writer.finish().unwrap();
    path
}

#[test]
fn keyframes_on_a_still_land_on_every_timeline_frame() {
    use crate::dispatch::tests::{import, test_dir};
    let dir = test_dir("keyframes-still");
    let mut session = Session::default();
    let timeline = ok(&mut session, ToolCall::CreateTimeline(create("T")))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let media = import(&mut session, &[&still(&dir)])["media"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let inserted = ok(
        &mut session,
        ToolCall::InsertClip(crate::InsertClipArgs {
            timeline_id: timeline.clone(),
            if_revision: None,
            media_id: media,
            at: 10,
            source_in: None,
            source_out: None,
            video_track: None,
            audio_track: None,
            video: true,
            audio: false,
        }),
    );
    let clip = inserted["clips"][0]["id"].as_str().unwrap().to_owned();
    let length = inserted["clips"][0]["length"].as_i64().unwrap();
    let set = |session: &mut Session, curves| {
        ok(
            session,
            ToolCall::SetKeyframes(SetKeyframesArgs {
                timeline_id: timeline.clone(),
                if_revision: None,
                clip_id: clip.clone(),
                curves,
                ease: Some(KeyframeEase::Hold),
            }),
        )
    };
    // Rotation first, at the still's own 25 fps mapping...
    set(
        &mut session,
        vec![keys(KeyframeParam::Rotation, vec![(10, 0.0), (40, 9.0)])],
    );
    // ...then a value per frame, which retimes the still.
    let result = set(
        &mut session,
        vec![keys(
            KeyframeParam::PositionX,
            (10..22).map(|f| (f, f as f32)).collect(),
        )],
    );
    assert_eq!(result["clips"][0]["length"].as_i64().unwrap(), length);
    let tl = ids::timeline_id(&session.project, &timeline).unwrap();
    let c = session.project.timelines[tl]
        .tracks
        .iter()
        .find_map(|t| t.clip(ClipId(clip.parse().unwrap())))
        .unwrap();
    let at = |frame| c.effects.transform.value_at(c.source_frame_at(frame));
    for frame in 10..22 {
        assert_eq!(at(frame).position[0], frame as f32, "frame {frame}");
    }
    assert_eq!(at(39).rotation, 0.0);
    assert_eq!(at(40).rotation, 9.0, "earlier keyframes keep their frame");
}

#[test]
fn exposure_keys_go_to_an_exposure_filter_added_once() {
    let mut session = Session::default();
    let (timeline, clip) = setup(&mut session);
    for _ in 0..2 {
        ok(
            &mut session,
            ToolCall::SetKeyframes(SetKeyframesArgs {
                timeline_id: timeline.clone(),
                if_revision: None,
                clip_id: clip.clone(),
                curves: vec![keys(KeyframeParam::Exposure, vec![(10, 0.0), (20, -4.0)])],
                ease: None,
            }),
        );
    }
    let tl = ids::timeline_id(&session.project, &timeline).unwrap();
    let c = session.project.timelines[tl]
        .tracks
        .iter()
        .find_map(|t| t.clip(ClipId(clip.parse().unwrap())))
        .unwrap();
    let exposure: Vec<_> = c
        .effects
        .filters
        .iter()
        .filter(|f| f.kind == vv_core::FilterKind::Exposure)
        .collect();
    assert_eq!(exposure.len(), 1);
    assert_eq!(exposure[0].amount.value_at(c.source_frame_at(15)), -2.0);
}
