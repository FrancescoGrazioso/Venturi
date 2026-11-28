# Venturi for Windows — fork notes

Fork of [VenturiVideo/Venturi](https://github.com/VenturiVideo/Venturi) that
builds and runs natively on Windows (MSVC), plus Windows-specific
performance work.

## Rule one: upstream always wins

- `master` is an exact mirror of `upstream/master`. Never commit to it.
- `windows` holds our changes as commits **on top of** upstream. Syncing
  replays them onto the latest upstream; in any conflict upstream's side is
  kept, and a commit of ours that upstream made redundant is dropped.
- Sync with `powershell -File fork/sync-upstream.ps1`: it updates `master`,
  rebases `windows` with `-X ours` (during a rebase "ours" is upstream),
  settles the conflicts `-X` cannot (modify/delete) in upstream's favour,
  tags a `backup/windows-<date>` of the old branch, runs `cargo check` and
  force-pushes with lease.
- "Upstream wins" is per hunk: a conflicting hunk of ours is lost while the
  rest of the commit stays, which can leave the build broken. That is what
  the final `cargo check` catches.
- If a dropped change was still needed, re-apply it as a new commit
  adapted to the new upstream code, never by reverting upstream.

To keep syncs painless:

- Prefer new files (`fork/`, `crates/*/src/windows.rs`) over edits to
  upstream files; when an upstream file must change, keep the edit small
  and additive (`#[cfg(windows)]` items, new match arms, appended sections).
- One concern per commit, so a conflict drops only what it touches.
- Never reformat or reorder upstream code.

## Build

Requirements: Rust (MSVC toolchain), Visual Studio Build Tools 2022, a
Vulkan driver (any recent AMD/NVIDIA/Intel driver ships one).

```powershell
powershell -File fork/setup-deps.ps1     # FFmpeg 8.1 dev build into .deps/, LLVM via winget
powershell -File fork/build-windows.ps1  # release build, FFmpeg DLLs copied next to the exe
target\release\vv-app.exe
```

For development, dot-source the environment (`. fork/env.ps1`) and use
cargo as usual: it sets `FFMPEG_DIR`, `LIBCLANG_PATH` and puts the FFmpeg
DLLs on `PATH`.

## What the fork changes

| Change | Files | Why |
|---|---|---|
| Physical memory via `GlobalMemoryStatusEx` | `vv-app/src/windows.rs`, `hw_decode.rs` | `sysconf` does not exist on Windows: the only compile error upstream has there |
| Attach-socket tests gated on `unix` | `vv-mcp/src/socket.rs` | they use Unix sockets only; the rest of the suite compiles on Windows |
| D3D11VA hardware decoding, default on Windows | `vv-media/src/hw.rs`, `vv-app/src/hw_decode.rs`, settings UI + locale | Vulkan video fails on AMD's Windows driver (`VK_ERROR_OUT_OF_DEVICE_MEMORY` allocating the pool), so playback fell back to the CPU |
| MCP attach on Windows: named pipe `\\.\pipe\venturi-mcp-<pid>` | `vv-mcp/src/socket_windows.rs`, hooks in `socket.rs` | upstream attaches over a Unix socket only. The pipe refuses remote clients and its DACL grants the current user only (the default also lets everyone read) |
| Review: comments for the agent, its replies and annotations | `crates/vv-review/` (new), `vv-mcp/src/review_tools.rs`, `vv-app/src/review_panel.rs`, `locales/review.yml`; hooks: workspace members, `ToolCall` variants, `server.rs`/`dispatch.rs` arms, one call each in `main.rs` (toolbar, window) and `timeline_ui.rs` (pins), the tool count in `tests/server.rs` | the video-review loop inside the editor; see `fork/plans/REVIEW.md` |
| OTIO `file://` URLs for Windows paths | `vv-core/src/otio/windows.rs`, `export.rs`, `import.rs` | exports wrote `file://C%3A%5C...`, which no other tool (Resolve included) reads |
| Windows CPU time + per-backend clip copies in `bench_hw_decode` | `vv-media/src/tests/decode.rs` | the bench measured no CPU time on Windows, and one failing backend marked the clip software for all the next ones |
| Build/sync scripts | `fork/` | |

## Measurements

Ryzen 5 9600X (12 threads), Radeon RX 7800 XT, release build,
`bench_hw_decode` (decode + transfer to system memory, 1200 frames):

| Clip | Decoder | fps | CPU time | open + first frame |
|---|---|---|---|---|
| HEVC 2160×3840 60 fps, 60 Mb/s, camera-like noise | software | 164 | 55.9 s | 205 ms |
| | **D3D11VA** | **171** | **4.3 s** | **33 ms** |
| H.264 1080×1920 30 fps (phone footage) | software | 674 | 17.9 s | 40 ms |
| | **D3D11VA** | **615** | **1.1 s** | **31 ms** |
| any | Vulkan video (AMD driver) | fails, falls back to software | | |

The transfer to system memory is ~3.6 ms of the ~5.9 ms per 4K frame.
`av_hwframe_map` on D3D11 measured the same as a transfer (it copies
through a staging texture too). Removing it means handing D3D11 textures
to wgpu directly (zero-copy): a much larger change, not started.

## Known gaps

- VST3 plugin hosting is Linux/macOS only upstream.
- No installer yet: `target\release\` with the DLLs is the portable build.

## Letting Claude work in the open window (MCP attach)

1. In Venturi, turn on **Settings > Integrations** (or start it with `--mcp`).
2. Register the bridge once, with the path of the exe you run:

   ```powershell
   claude mcp add venturi -- C:\path\to\target\release\vv-app.exe mcp --attach
   ```

With several windows open, add `--pid <process id>`. Everything else
works as in upstream's `docs/MCP.md`.

## Reviewing an edit with Claude

The **Review** toggle in the toolbar opens the panel.

- **Comment**: stop where you want and press `C` (or pick *selected clips*
  or *whole timeline*), choose a kind (to change, to remove, I like it,
  idea, question), write, Ctrl+Enter. Pins in the marker lane show where
  the comments are; a click opens one.
- **Hand over**: tell Claude "ho finito la review". Attached to the
  window, it reads the comments (`get_review`), edits, and answers each
  one (`reply_comment`), marking it addressed. Its answers appear under
  your comments; answering back reopens one.
- **Moments**: Claude annotates what it did and why (`annotate`); the tab
  lists them in timeline order and highlights the ones under the playhead.
- Comments follow the material they were made on through cuts and
  ripples; a comment whose material was cut out says so.
- Saved in `<project>.vvproj.review.json`, next to the project, on every
  change (a project without a file keeps them until its first save).
  Not part of the project or of undo.
