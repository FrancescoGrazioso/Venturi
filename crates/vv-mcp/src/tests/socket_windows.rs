use super::*;
use crate::{channel, run_headless};
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::{ClientHandler, ServiceExt};
use vv_session::Session;

#[derive(Clone, Default)]
struct Client;

impl ClientHandler for Client {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default()
    }
}

/// A name no other test or editor uses: pipes are machine-wide.
fn test_pipe(name: &str) -> PathBuf {
    PathBuf::from(format!(
        r"\\.\pipe\vv-mcp-test-{name}-{}",
        std::process::id()
    ))
}

fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !condition() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[tokio::test]
async fn clients_connect_through_the_pipe_and_are_counted() {
    let (handle, inbox) = channel(|| {});
    let host = std::thread::spawn(move || {
        run_headless(Session::default(), inbox);
    });
    let server = start_at(handle, test_pipe("serve")).unwrap();
    let path = server.path().to_owned();

    let mut clients = Vec::new();
    for expected in 1..=2 {
        let pipe = open(&path).unwrap();
        let client = Client.serve(pipe).await.unwrap();
        wait_for("the client is counted", || server.clients() == expected);
        let project = client
            .call_tool(CallToolRequestParams::new("get_project"))
            .await
            .unwrap();
        assert_eq!(project.is_error, Some(false));
        clients.push(client);
    }

    for client in clients {
        client.cancel().await.unwrap();
    }
    wait_for("the clients are gone", || server.clients() == 0);
    drop(server);
    assert!(open(&path).is_err(), "the pipe is gone with the server");
    host.join().unwrap();
}

#[test]
fn a_second_server_on_the_same_name_fails() {
    let path = test_pipe("taken");
    let (handle, _inbox) = channel(|| {});
    let _first = start_at(handle.clone(), path.clone()).unwrap();
    assert!(start_at(handle, path).is_err());
}

#[test]
fn live_pipes_lists_the_editors_by_pid() {
    let (handle, _inbox) = channel(|| {});
    let pid = std::process::id();
    let _server = start_at(handle, pipe_path(pid)).unwrap();
    assert!(live_pipes().contains(&(pid, pipe_path(pid))));
}

#[test]
fn choose_needs_a_pid_only_when_several_editors_serve() {
    let one = [(7, pipe_path(7))];
    assert_eq!(choose(None, &one).unwrap(), pipe_path(7));
    assert!(choose(None, &[]).is_err());
    let two = [(7, pipe_path(7)), (9, pipe_path(9))];
    let several = choose(None, &two).unwrap_err().to_string();
    assert!(several.contains("7, 9"), "{several}");
    assert_eq!(choose(Some(9), &two).unwrap(), pipe_path(9));
    assert!(choose(Some(8), &two).is_err());
}

#[test]
fn the_sid_is_a_user_sid() {
    let sid = current_user_sid().unwrap();
    assert!(sid.starts_with("S-1-5-"), "{sid}");
}
