use super::*;
use vv_core::{Rational, Timeline, Track, TrackKind};

const MEDIA: u64 = 5;

fn clip(id: u64, source_in: FrameIdx, source_out: FrameIdx, start: FrameIdx) -> Clip {
    Clip::from_source_range(
        ClipId(id),
        ClipSource::Media(MediaId::from_raw(MEDIA)),
        source_in,
        source_out,
        start,
        Rational::one(),
    )
}

/// V1 plays media frames 100..200 at timeline 0..100, then 300..400 at
/// 100..200.
fn project() -> (Project, TimelineId) {
    let mut project = Project::default();
    let mut video = Track::new(TrackKind::Video);
    video.clips = vec![clip(1, 100, 200, 0), clip(2, 300, 400, 100)];
    let timeline = project.timelines.insert(Timeline {
        name: "T".into(),
        fps: Rational::new(25, 1),
        resolution: (1920, 1080),
        tracks: vec![video],
        markers: Vec::new(),
        master: Default::default(),
    });
    (project, timeline)
}

fn at(frame: FrameIdx) -> Position {
    Position::At {
        start: frame,
        end: frame + 1,
    }
}

#[test]
fn a_frame_anchor_records_the_material_under_it() {
    let (project, timeline) = project();
    assert_eq!(
        frame_anchor(&project, timeline, 130),
        Anchor::Frame {
            frame: 130,
            clip: Some(2),
            offset: 30,
            material: Some(Material {
                media: MEDIA,
                source_frame: 330,
            }),
        }
    );
}

#[test]
fn a_frame_follows_its_material_when_the_clip_moves() {
    let (mut project, timeline) = project();
    let anchor = frame_anchor(&project, timeline, 130);
    // The first clip is deleted and the second rippled to the start.
    let video = &mut project.timelines[timeline].tracks[0];
    video.clips.remove(0);
    video.clips[0].timeline_start = 0;
    assert_eq!(resolve(&project, timeline.raw(), &anchor), at(30));
}

#[test]
fn a_frame_whose_material_was_cut_out_is_gone() {
    let (mut project, timeline) = project();
    let anchor = frame_anchor(&project, timeline, 130);
    project.timelines[timeline].tracks[0].clips.remove(1);
    assert_eq!(resolve(&project, timeline.raw(), &anchor), Position::Gone);
}

#[test]
fn the_same_clip_wins_when_the_material_is_used_twice() {
    let (mut project, timeline) = project();
    project.timelines[timeline].tracks[0]
        .clips
        .push(clip(3, 300, 400, 500));
    let later = frame_anchor(&project, timeline, 530);
    assert_eq!(resolve(&project, timeline.raw(), &later), at(530));
}

#[test]
fn a_frame_over_a_gap_stays_where_it_was() {
    let (project, timeline) = project();
    let anchor = frame_anchor(&project, timeline, 250);
    assert_eq!(
        anchor,
        Anchor::Frame {
            frame: 250,
            clip: None,
            offset: 0,
            material: None
        }
    );
    assert_eq!(resolve(&project, timeline.raw(), &anchor), at(250));
}

#[test]
fn clips_span_from_the_first_to_the_last() {
    let (project, timeline) = project();
    let anchor = clip_anchor([ClipId(2), ClipId(1), ClipId(2)]);
    assert_eq!(anchor, Anchor::Clips { clips: vec![1, 2] });
    assert_eq!(
        resolve(&project, timeline.raw(), &anchor),
        Position::At { start: 0, end: 200 }
    );
    let gone = clip_anchor([ClipId(9)]);
    assert_eq!(resolve(&project, timeline.raw(), &gone), Position::Gone);
}

#[test]
fn everything_on_a_deleted_timeline_is_gone() {
    let (project, _) = project();
    assert_eq!(resolve(&project, 999, &Anchor::Timeline), Position::Gone);
}

#[test]
fn a_frame_on_a_clip_without_material_follows_the_clip() {
    let (mut project, timeline) = project();
    let mut title = clip(7, 0, 50, 300);
    title.source = ClipSource::Text;
    project.timelines[timeline].tracks[0].clips.push(title);
    let anchor = frame_anchor(&project, timeline, 320);
    project.timelines[timeline].tracks[0].clips[2].timeline_start = 400;
    assert_eq!(resolve(&project, timeline.raw(), &anchor), at(420));
}
