use super::*;

#[test]
fn a_drive_path_is_a_three_slash_url() {
    assert_eq!(
        file_url(Path::new(r"C:\Media\a video.mp4")),
        "file:///C:/Media/a%20video.mp4"
    );
}

#[test]
fn a_unc_path_puts_the_host_in_the_authority() {
    assert_eq!(
        file_url(Path::new(r"\\nas\footage\b roll.mov")),
        "file://nas/footage/b%20roll.mov"
    );
    assert_eq!(
        file_url(Path::new(r"\\?\UNC\nas\footage\x.mov")),
        "file://nas/footage/x.mov"
    );
}

#[test]
fn a_verbatim_drive_path_loses_its_prefix() {
    assert_eq!(file_url(Path::new(r"\\?\D:\x.mov")), "file:///D:/x.mov");
}

#[test]
fn a_path_without_a_drive_is_not_tied_to_the_current_one() {
    assert_eq!(file_url(Path::new("/tmp/a.mp4")), "file:///tmp/a.mp4");
}

#[test]
fn url_paths_of_every_form_become_windows_paths() {
    assert_eq!(
        native_path("/C:/Media/a video.mp4"),
        r"C:\Media\a video.mp4"
    );
    assert_eq!(native_path("/C|/Media/a.mp4"), r"C:\Media\a.mp4");
    assert_eq!(native_path(r"C:\Media\a.mp4"), r"C:\Media\a.mp4");
    assert_eq!(native_path("nas/footage/x.mov"), r"\\nas\footage\x.mov");
    assert_eq!(native_path("//nas/footage/x.mov"), r"\\nas\footage\x.mov");
    assert_eq!(native_path("/tmp/a.mp4"), r"\tmp\a.mp4");
}
