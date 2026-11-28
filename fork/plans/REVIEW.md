# REVIEW — comment-driven editing with Claude, inside Venturi

**Status:** P0, P2 and P3 done (2026-11-28). P1 skipped: the panel was built
directly; the loop was tested end to end over attach (comments from the
panel, cuts, replies and annotations from MCP, reload from the file).
Usage in `fork/README.md`.

## 1. Where it comes from

`random_projects/video-review/` is a small local web app (Node server +
one page, ~1 500 lines) used on `weekend-vlog-muse`. The loop:

1. Claude edits the video with scripts, renders a draft `vN.mp4` and
   writes a **map of moments** (`review/data/vN.json`): scenes, and per
   item (clip, text, graphic, audio) its time range, *what* it is,
   *details* and *why* it was done.
2. The user watches the draft in the page. On the right, the moments;
   the ones on screen light up. They leave **comments** anchored to an
   item, a scene, an instant or the whole video, with a kind (`change`,
   `remove`, `like`, `idea`, `question`). Saved to
   `review/comments/vN.json`.
3. The user writes "ho finito la review" in the chat. Claude reads the
   file, applies the changes, renders `vN+1`, writes its map, and writes a
   `reply` + `status: "done"` on each comment. The page polls every 4 s.

What made it work: comments anchored to *what is on screen*, the *why*
of each choice next to the video, one reply per comment, and nothing to
save.

What it cannot do: the user only sees rendered drafts. Every round costs
a full render, the comments on `vN` do not carry to `vN+1`, and the user
cannot touch the edit themself.

## 2. What Venturi already has

- **A live MCP server** (`vv-mcp`): Claude can read the project and
  timeline, cut, move, trim, add titles, set properties, render a frame,
  measure audio, export. Every call is one undo step, with revision
  checks against concurrent edits.
- **Attached mode**: Claude works *in the window the user has open*, on
  the same project, and the user sees each change. `get_state` returns
  the playhead and the user's selection ("cut *this*").
- **Markers** with a note, a color and a range, drawn in a lane under the
  ruler, editable in the UI and through MCP (`add/edit/delete_marker`,
  `get_markers`).
- **Stable ids** for clips, markers and media; `delete_ranges` with
  `media_id` finds source material wherever it ended up after edits.

So the heavy half of video-review (the editor Claude drives, the player,
the timeline) exists already, and better: no render per round.

**Blocker:** attached mode uses a Unix socket. On Windows `SocketServer`
and `bridge_stdio` return "not supported yet". Without it, Claude and the
window would be editing two copies of the project.

## 3. Mapping

| video-review | In Venturi |
|---|---|
| Draft `vN.mp4` | The live timeline. A "round" is the set of comments open when the user hands over |
| Map of moments (what / why per item) | **Annotations** Claude writes through MCP on clips or ranges |
| Comment on an item / scene / instant / whole video | Comment anchored to clips / a range / a frame / the timeline |
| Comment kinds | Same five kinds |
| `reply` + `status: done` | Thread on the comment: Claude replies through MCP, marks it done; the user can answer back |
| Page polling the JSON file | The panel reads in-process state every frame (egui) |
| Timeline of colored blocks | Venturi's real timeline, with pins for comments |
| "Ho finito la review" in chat | Same trigger. Claude then calls `get_review` |

### Anchoring that survives edits

A comment stores the timeline frame it was made at **and** what was
there: the clip id and the source position (media id + source frame) of
the topmost video clip and the linked audio. After edits it is shown
where that material now is (like `delete_ranges` with `media_id`). If the
material is gone, the comment says so: for a `remove` comment that is the
expected outcome. Comments on the whole timeline have no anchor.

### Storage: a sidecar file, not the project format

`<project>.vvproj.review.json`, next to the project, saved on every
change (atomic write, as video-review does).

- No change to `Project`, `Command` or the `.vvproj` format: upstream
  owns those, and with "upstream always wins" any field we add there is
  at risk on every sync. A project opened in upstream Venturi stays
  valid.
- Comments are a conversation, not edits: outside undo history, as in
  video-review.
- Readable from disk too, so Claude can still read a review without the
  window (headless mode, or before Windows attach exists).

## 4. Plan

### P0. Attach on Windows

`vv-mcp/src/socket_windows.rs`: named pipe `\\.\pipe\venturi-mcp-<pid>`
served with `tokio::net::windows::named_pipe` (remote clients rejected,
current-user ACL); `bridge_stdio` opens the pipe; live editors found by
listing `\\.\pipe\`. Hooks: the `#[cfg(not(unix))]` stubs in `socket.rs`
become calls into the new file. **Useful on its own:** it is what makes
MCP attach work on Windows at all.

Estimate: half a day to a day, with a test that drives a window from
`vv-app mcp --attach`.

### P1. Try the loop with markers (no new code beyond P0)

Before building a panel, check that the loop works for real editing:
the user leaves markers with notes (yellow = to do), says "ho finito",
Claude reads `get_markers`, edits, and answers by editing the note
(`✓ …`) and turning the marker green. An hour of real use tells what
the panel must have.

### P2. Review model + MCP tools

New files, no change to upstream types:

- `vv-app/src/review.rs`: `Comment { id, kind, anchor, text, status,
  thread: Vec<Message{author, text, at}> }`, `Annotation { id, anchor,
  title, what, why }`, load/save of the sidecar, anchor resolution
  against the current timeline. Unit tests in `src/tests/review.rs`.
- `vv-mcp/src/review_tools.rs`:
  - `get_review(timeline_id, status?)`: comments with their resolved
    position, the clips under them, their thread.
  - `reply_comment(comment_id, text, status?)`.
  - `annotate(timeline_id, clip_ids | range, title, what?, why?)`,
    `delete_annotation(id)`: the map of moments.
- Hooks (additive): new `ToolCall` variants, new tool methods in
  `server.rs`, a `ReviewStore` handed to the dispatch next to the
  `Session`.

Estimate: one to one and a half days.

### P3. Review panel

- A **Review** tab in the toolbar (next to Media, Effects, Curves,
  Mixer, Color), with:
  - the composer: kind pills, target (*this frame* / *selected clips* /
    *whole timeline*), text, Ctrl+Enter;
  - **Comments**: open and done, Claude's replies, click to seek;
  - **Moments**: Claude's annotations in timeline order, the ones under
    the playhead highlighted, with their *why*.
- Comment pins on the timeline, in their own thin lane under the
  markers (own module, one hook in `timeline_ui.rs`).
- `C` comments at the playhead, as in video-review.
- Locale entries in `en` and `it`.

Estimate: one and a half to two days.

### Total

About 3 to 5 days of work. P0 and P1 first: they cost little and tell
whether P2–P3 are worth building as planned.

## 5. Risks and open questions

- **Upstream may build its own review/comments.** Our code is in new
  files and a sidecar, so a sync would not break it; but we would then
  have two features to reconcile. Keep an eye on upstream's `plans/`.
- **Hand-over trigger.** MCP cannot wake Claude from the editor. The
  chat message stays the trigger; the panel can offer a button that
  copies "ho finito la review" or shows how many comments are open.
- **Rendered-video review stays useful** (final export, a viewer other
  than the editor): `video-review/` keeps that role.
- **Whether comments need to travel with the project** (e.g. sent to
  someone else): the sidecar has to be copied with it.
