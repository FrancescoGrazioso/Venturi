//! Attach mode on Windows: one named pipe per editor,
//! `\\.\pipe\venturi-mcp-<pid>`, that only the current user can open and
//! that refuses remote clients.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};

use super::SocketServer;
use crate::McpHandle;

const PIPE_DIR: &str = r"\\.\pipe\";
const PREFIX: &str = "venturi-mcp-";

pub(super) fn pipe_path(pid: u32) -> PathBuf {
    PathBuf::from(format!("{PIPE_DIR}{PREFIX}{pid}"))
}

/// The editors serving MCP, by pid. Unlike a socket file, a pipe vanishes
/// with its last server handle: there are no leftovers to clean.
pub(super) fn live_pipes() -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(PIPE_DIR) else {
        return Vec::new();
    };
    let mut live: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry
                .file_name()
                .to_str()?
                .strip_prefix(PREFIX)?
                .parse()
                .ok()?;
            Some((pid, pipe_path(pid)))
        })
        .collect();
    live.sort();
    live
}

pub(super) fn start(handle: McpHandle) -> io::Result<SocketServer> {
    start_at(handle, pipe_path(std::process::id()))
}

pub(super) fn start_at(handle: McpHandle, path: PathBuf) -> io::Result<SocketServer> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // Created before the thread, so that a name already taken fails here.
    let first = {
        let _context = runtime.enter();
        create(&path, true)?
    };
    let clients = Arc::new(AtomicUsize::new(0));
    let (shutdown, stop) = tokio::sync::oneshot::channel();
    let thread = std::thread::spawn({
        let (clients, path) = (clients.clone(), path.clone());
        move || runtime.block_on(accept(first, path, handle, clients, stop))
    });
    Ok(SocketServer {
        path,
        clients,
        shutdown: Some(shutdown),
        thread: Some(thread),
    })
}

/// `first`: fail if another process already serves this name, instead of
/// becoming one more instance of its pipe.
fn create(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    let mut security = UserOnly::new()?;
    // SAFETY: the attributes and their descriptor outlive the call.
    unsafe { options.create_with_security_attributes_raw(path, security.attributes()) }
}

async fn accept(
    mut server: NamedPipeServer,
    path: PathBuf,
    handle: McpHandle,
    clients: Arc<AtomicUsize>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) {
    use rmcp::ServiceExt;
    loop {
        let connected = tokio::select! {
            _ = &mut stop => return,
            connected = server.connect() => connected,
        };
        // The next instance must exist before this one is handed over, or
        // a client connecting meanwhile finds no pipe.
        let Ok(next) = create(&path, false) else {
            return;
        };
        let stream = std::mem::replace(&mut server, next);
        if connected.is_err() {
            continue;
        }
        let server = crate::VenturiServer::new(handle.clone());
        let (clients, handle) = (clients.clone(), handle.clone());
        clients.fetch_add(1, Ordering::Relaxed);
        handle.notify();
        tokio::spawn(async move {
            if let Ok(service) = server.serve(stream).await {
                let _ = service.waiting().await;
            }
            clients.fetch_sub(1, Ordering::Relaxed);
            handle.notify();
        });
    }
}

/// `vv-app mcp --attach [--pid N]` on Windows.
pub(super) fn bridge_stdio(pid: Option<u32>) -> io::Result<()> {
    let path = choose(pid, &live_pipes())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let pipe = open(&path)?;
        let (mut from_pipe, mut to_pipe) = tokio::io::split(pipe);
        let (mut stdin, mut stdout) = (tokio::io::stdin(), tokio::io::stdout());
        // A pipe has no half-close: whichever side ends, the bridge ends.
        tokio::select! {
            sent = pump(&mut stdin, &mut to_pipe) => sent,
            received = pump(&mut from_pipe, &mut stdout) => received,
        }
    });
    // The stdin reader is a blocking thread that may never return.
    runtime.shutdown_background();
    result
}

fn choose(pid: Option<u32>, live: &[(u32, PathBuf)]) -> io::Result<PathBuf> {
    use io::{Error, ErrorKind};
    match (pid, live) {
        (Some(pid), _) => live
            .iter()
            .find(|(p, _)| *p == pid)
            .map(|(_, path)| path.clone())
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::NotFound,
                    format!("no Venturi window with pid {pid} is serving MCP"),
                )
            }),
        (None, [(_, path)]) => Ok(path.clone()),
        (None, []) => Err(Error::new(
            ErrorKind::NotFound,
            "no Venturi window is serving MCP: enable it in Settings > Integrations, \
             or start Venturi with --mcp",
        )),
        (None, several) => {
            let pids: Vec<String> = several.iter().map(|(pid, _)| pid.to_string()).collect();
            Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "several Venturi windows serve MCP (pids {}): choose one with --pid",
                    pids.join(", ")
                ),
            ))
        }
    }
}

/// Retries while the server is between two instances (`ERROR_PIPE_BUSY`).
fn open(path: &Path) -> io::Result<NamedPipeClient> {
    const ERROR_PIPE_BUSY: i32 = 231;
    let mut attempts = 0;
    loop {
        match ClientOptions::new().open(path) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < 100 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Forwards each read as soon as it arrives.
async fn pump(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
) -> io::Result<()> {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = from.read(&mut buffer).await?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buffer[..n]).await?;
        to.flush().await?;
    }
}

/// A security descriptor granting the pipe to the current user only: the
/// default one also lets everyone open it for reading.
struct UserOnly {
    descriptor: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR,
    attributes: windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
}

impl UserOnly {
    fn new() -> io::Result<Self> {
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{})", current_user_sid()?)
            .encode_utf16()
            .chain([0])
            .collect();
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: a NUL-terminated string and an out-pointer.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            descriptor,
            attributes: windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
                nLength: size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            },
        })
    }

    fn attributes(&mut self) -> *mut std::ffi::c_void {
        (&mut self.attributes as *mut windows_sys::Win32::Security::SECURITY_ATTRIBUTES).cast()
    }
}

impl Drop for UserOnly {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { windows_sys::Win32::Foundation::LocalFree(self.descriptor) };
    }
}

fn current_user_sid() -> io::Result<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: each call gets valid out-pointers; the token is closed and the
    // string freed on every path after they are obtained.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        // u64s: TOKEN_USER holds a pointer and must be aligned for it.
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        let ok = GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), len, &mut len);
        CloseHandle(token);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let user = &*(buffer.as_ptr() as *const TOKEN_USER);
        let mut text = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(sid)
    }
}

#[cfg(test)]
#[path = "tests/socket_windows.rs"]
mod tests;
