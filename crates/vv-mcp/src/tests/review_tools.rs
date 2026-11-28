use super::*;
use crate::dispatch::tests::{create, error, ok, test_dir};
use crate::{AddSolidColorArgs, DeleteClipsArgs, ToolCall};

fn solid(session: &mut Session, timeline: &str, at: i64, duration: i64) -> String {
    let result = ok(
        session,
        ToolCall::AddSolidColor(AddSolidColorArgs {
            timeline_id: timeline.into(),
            if_revision: None,
            at,
            duration: Some(duration),
            track: None,
            color: None,
        }),
    );
    result["clips"][0]["id"].as_str().unwrap().to_owned()
}

fn review(session: &mut Session) -> Value {
    ok(
        session,
        ToolCall::GetReview(GetReviewArgs {
            timeline_id: None,
            status: None,
        }),
    )
}

#[test]
fn the_agent_reads_comments_where_they_are_now_and_answers_them() {
    let dir = test_dir("review");
    let mut session = Session::default();
    let timeline = ok(&mut session, ToolCall::CreateTimeline(create("T")))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let first = solid(&mut session, &timeline, 0, 50);
    let second = solid(&mut session, &timeline, 50, 50);
    let project_file = dir.join("edit.vvproj");
    session.save_to(&project_file).unwrap();

    // The user comments on frame 60, in the second clip, from the panel.
    let tl = ids::timeline_id(&session.project, &timeline).unwrap();
    let anchor = vv_review::frame_anchor(&session.project, tl, 60);
    let comment = vv_review::open(session.path()).add_comment(
        tl.raw(),
        anchor,
        Kind::Remove,
        "Too long here".into(),
        Author::User,
    );

    // Deleting the first clip with ripple moves that frame to 10.
    ok(
        &mut session,
        ToolCall::DeleteClips(DeleteClipsArgs {
            timeline_id: timeline.clone(),
            if_revision: None,
            clip_ids: vec![first],
            ripple: true,
        }),
    );
    let read = review(&mut session);
    assert_eq!(read["open_comments"], 1);
    let c = &read["comments"][0];
    assert_eq!(c["id"], comment.to_string());
    assert_eq!(c["kind"], "remove");
    assert_eq!(c["position"]["start"], 10);
    assert_eq!(c["under"][0]["clip_id"], second);
    assert_eq!(c["under"][0]["track"], "V1");
    assert_eq!(c["thread"][0]["author"], "user");

    ok(
        &mut session,
        ToolCall::ReplyComment(ReplyCommentArgs {
            comment_id: comment.to_string(),
            text: Some("Shortened to 2 s".into()),
            status: Some(StatusArg::Done),
        }),
    );
    let read = review(&mut session);
    assert_eq!(read["open_comments"], 0);
    assert_eq!(read["comments"][0]["status"], "done");
    assert_eq!(read["comments"][0]["thread"][1]["author"], "agent");
    assert!(
        vv_review::sidecar_path(&project_file).exists(),
        "saved next to the project"
    );

    let annotation = ok(
        &mut session,
        ToolCall::Annotate(AnnotateArgs {
            timeline_id: timeline.clone(),
            title: "Red background".into(),
            what: None,
            why: Some("Matches the logo".into()),
            clip_ids: Some(vec![second.clone()]),
            start: None,
            end: None,
        }),
    )["annotation_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let read = review(&mut session);
    assert_eq!(read["annotations"][0]["position"]["start"], 0);
    assert_eq!(read["annotations"][0]["why"], "Matches the logo");

    let deleted = ok(
        &mut session,
        ToolCall::DeleteAnnotations(DeleteAnnotationsArgs {
            annotation_ids: vec![annotation],
        }),
    );
    assert_eq!(deleted["deleted"], 1);
}

#[test]
fn bad_arguments_are_refused_with_a_reason() {
    let mut session = Session::default();
    let timeline = ok(&mut session, ToolCall::CreateTimeline(create("T")))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let reply = error(
        &mut session,
        ToolCall::ReplyComment(ReplyCommentArgs {
            comment_id: "1".into(),
            text: None,
            status: None,
        }),
    );
    assert!(reply.contains("text"), "{reply}");
    let range = error(
        &mut session,
        ToolCall::Annotate(AnnotateArgs {
            timeline_id: timeline,
            title: "x".into(),
            what: None,
            why: None,
            clip_ids: None,
            start: Some(10),
            end: None,
        }),
    );
    assert!(range.contains("start"), "{range}");
}
