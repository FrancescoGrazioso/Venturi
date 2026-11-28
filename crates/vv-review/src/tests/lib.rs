use super::*;

fn temp_project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vv-review-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("edit.vvproj");
    let _ = std::fs::remove_file(sidecar_path(&project));
    project
}

#[test]
fn the_sidecar_sits_next_to_the_project() {
    assert_eq!(
        sidecar_path(Path::new("dir/edit.vvproj")),
        Path::new("dir/edit.vvproj.review.json")
    );
}

#[test]
fn a_reply_from_the_user_reopens_the_comment() {
    let mut review = Review::default();
    let id = review.add_comment(
        1,
        Anchor::Timeline,
        Kind::Change,
        "Shorter".into(),
        Author::User,
    );
    review.reply(
        id,
        Author::Agent,
        Some("Cut 2 s".into()),
        Some(Status::Done),
    );
    assert_eq!(review.comments[0].status, Status::Done);
    review.reply(id, Author::User, Some("Still long".into()), None);
    assert_eq!(review.comments[0].status, Status::Open);
    assert_eq!(review.comments[0].thread.len(), 3);
    assert_eq!(review.comments[0].text(), "Shorter");
}

#[test]
fn editing_a_comment_reopens_it() {
    let mut review = Review::default();
    let id = review.add_comment(1, Anchor::Timeline, Kind::Like, "Ok".into(), Author::User);
    review.reply(id, Author::Agent, None, Some(Status::Done));
    assert!(review.edit_comment(id, Kind::Change, "Not ok".into()));
    assert_eq!(review.comments[0].status, Status::Open);
    assert_eq!(review.comments[0].kind, Kind::Change);
}

#[test]
fn ids_are_shared_by_comments_and_annotations() {
    let mut review = Review::default();
    let c = review.add_comment(1, Anchor::Timeline, Kind::Idea, "x".into(), Author::User);
    let a = review.annotate(
        1,
        Anchor::Timeline,
        "Hook".into(),
        String::new(),
        String::new(),
    );
    assert_ne!(c, a);
    assert_eq!(review.delete_annotations(&[a, 42]), 1);
}

#[test]
fn a_review_round_trips_through_its_file() {
    let project = temp_project("round-trip");
    let mut review = Review::default();
    review.add_comment(
        3,
        Anchor::Frame {
            frame: 12,
            clip: Some(4),
            offset: 2,
            material: Some(Material {
                media: 2,
                source_frame: 40,
            }),
        },
        Kind::Remove,
        "Cut this".into(),
        Author::User,
    );
    save(&project, &review).unwrap();
    assert_eq!(load(&project).unwrap(), review);
    assert!(!sidecar_path(&project).with_extension("json.tmp").exists());
}

#[test]
fn a_project_without_a_review_file_has_an_empty_review() {
    let project = temp_project("missing");
    assert!(load(&project).unwrap().is_empty());
}

/// The store is process-wide: its scenarios run in one test, in order.
#[test]
fn the_store_follows_the_open_project() {
    let first = temp_project("store-first");
    let second = temp_project("store-second");

    // Made before the project had a file: kept once it is saved.
    open(None).add_comment(
        1,
        Anchor::Timeline,
        Kind::Idea,
        "Early".into(),
        Author::User,
    );
    assert!(!open(Some(&first)).is_empty());
    assert_eq!(load(&first).unwrap().comments.len(), 1);

    // Another project: its own review.
    assert!(open(Some(&second)).is_empty());
    open(Some(&second)).add_comment(1, Anchor::Timeline, Kind::Like, "Two".into(), Author::User);
    assert_eq!(load(&second).unwrap().comments[0].text(), "Two");

    // Back to the first: read from its file.
    assert_eq!(open(Some(&first)).comments[0].text(), "Early");

    // A new project starts empty and does not touch the files.
    assert!(open(None).is_empty());
    assert_eq!(load(&first).unwrap().comments.len(), 1);
}
