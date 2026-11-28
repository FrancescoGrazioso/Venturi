//! Review panel (this fork): the user comments on the timeline for the
//! agent, and reads its replies and its annotations of what it did and why.
//! The comments live in `vv_review`; the agent reaches them through MCP.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

use egui::{Color32, RichText};
use vv_core::{ClipColor, ClipId, FrameIdx, Id, Project, TimelineId};
use vv_review::{Anchor, Author, Comment, Kind, Position, Status};

use crate::theme;
use crate::timeline_ui::format_timecode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Frame,
    Clips,
    Timeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Comments,
    Moments,
}

struct PanelState {
    kind: Kind,
    target: Target,
    text: String,
    editing: Option<u64>,
    replying: Option<(u64, String)>,
    confirm_delete: Option<u64>,
    tab: Tab,
    show_done: bool,
    focus_composer: bool,
    /// Picked from a pin on the timeline: scrolled to once.
    reveal: Option<u64>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            kind: Kind::Change,
            target: Target::Frame,
            text: String::new(),
            editing: None,
            replying: None,
            confirm_delete: None,
            tab: Tab::Comments,
            show_done: true,
            focus_composer: false,
            reveal: None,
        }
    }
}

static STATE: Mutex<Option<PanelState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut PanelState) -> R) -> R {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(state.get_or_insert_with(PanelState::default))
}

fn open_id() -> egui::Id {
    egui::Id::new("fork_review_panel_open")
}

fn is_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| *d.get_persisted_mut_or_default::<bool>(open_id()))
}

fn set_open(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_persisted(open_id(), open));
}

fn kind_label(kind: Kind) -> String {
    match kind {
        Kind::Change => t!("review.kind_change"),
        Kind::Remove => t!("review.kind_remove"),
        Kind::Like => t!("review.kind_like"),
        Kind::Idea => t!("review.kind_idea"),
        Kind::Question => t!("review.kind_question"),
    }
    .into_owned()
}

fn kind_color(kind: Kind) -> Color32 {
    let color = match kind {
        Kind::Change => ClipColor::Orange,
        Kind::Remove => ClipColor::Red,
        Kind::Like => ClipColor::Green,
        Kind::Idea => ClipColor::Cyan,
        Kind::Question => ClipColor::Purple,
    };
    let (r, g, b) = color.rgb();
    Color32::from_rgb(r, g, b)
}

fn timecode(frame: FrameIdx, fps: f64) -> String {
    format_timecode(frame as f64 / fps, fps)
}

/// The toolbar's Review toggle, drawn like the other panel toggles.
pub(crate) fn toolbar_toggle(ui: &mut egui::Ui) {
    const ICON: f32 = 14.0;
    const PADDING: f32 = 6.0;
    let mut on = is_open(ui.ctx());
    let galley = ui.painter().layout_no_wrap(
        t!("review.toolbar").into_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        Color32::PLACEHOLDER,
    );
    let size = egui::vec2(
        PADDING * 3.0 + ICON + galley.size().x,
        ui.spacing().interact_size.y,
    );
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        on = !on;
        set_open(ui.ctx(), on);
    }
    let visuals = ui.style().interact_selectable(&response, on);
    let painter = ui.painter();
    if on || response.hovered() {
        painter.rect_filled(rect, 3.0, visuals.weak_bg_fill);
    }
    let color = visuals.fg_stroke.color;
    // A speech bubble.
    let c = egui::pos2(rect.left() + PADDING + ICON / 2.0, rect.center().y - 1.0);
    let stroke = egui::Stroke::new(1.3, color);
    let bubble = egui::Rect::from_center_size(c, egui::vec2(12.0, 9.0));
    painter.rect_stroke(bubble, 2.5, stroke, egui::StrokeKind::Middle);
    painter.line_segment(
        [
            bubble.left_bottom() + egui::vec2(3.0, 0.0),
            bubble.left_bottom() + egui::vec2(1.5, 3.5),
        ],
        stroke,
    );
    painter.galley(
        egui::pos2(
            rect.left() + PADDING * 2.0 + ICON,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
}

/// What the panel needs from the editor.
pub(crate) struct Editor<'a> {
    pub project: &'a Project,
    pub project_path: Option<&'a Path>,
    pub timeline: Option<TimelineId>,
    pub playhead: FrameIdx,
    pub selected: &'a BTreeSet<(usize, ClipId)>,
}

/// Shows the panel when open; returns a frame to move the playhead to.
pub(crate) fn show(ctx: &egui::Context, editor: Editor) -> Option<FrameIdx> {
    // Followed every frame, open or not: the pins and the agent's tools
    // read the review of the project on screen.
    let mut review = vv_review::open(editor.project_path);

    let typing = ctx.memory(|m| m.focused().is_some());
    let comment_key = ctx.input(|i| i.key_pressed(egui::Key::C) && i.modifiers.is_none());
    if comment_key && !typing && editor.timeline.is_some() {
        set_open(ctx, true);
        with_state(|s| {
            s.target = Target::Frame;
            s.tab = Tab::Comments;
            s.focus_composer = true;
        });
    }
    if !is_open(ctx) {
        return None;
    }

    let mut open = true;
    let mut seek = None;
    egui::Window::new(t!("review.title"))
        .id(egui::Id::new("fork_review_panel"))
        .open(&mut open)
        .default_width(380.0)
        .default_height(560.0)
        .default_pos(ctx.content_rect().right_top() + egui::vec2(-420.0, 60.0))
        .show(ctx, |ui| {
            let Some(timeline) = editor
                .timeline
                .filter(|t| editor.project.timelines.contains_key(*t))
            else {
                ui.label(t!("review.no_timeline"));
                return;
            };
            with_state(|state| {
                let fps = editor.project.timelines[timeline].fps.as_f64();
                composer(ui, state, &mut review, &editor, timeline, fps);
                ui.separator();
                let on_timeline: Vec<&Comment> = review
                    .comments
                    .iter()
                    .filter(|c| c.timeline == timeline.raw())
                    .collect();
                let open_count = on_timeline
                    .iter()
                    .filter(|c| c.status == Status::Open)
                    .count();
                let total = on_timeline.len();
                let moment_count = review
                    .annotations
                    .iter()
                    .filter(|a| a.timeline == timeline.raw())
                    .count();
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut state.tab,
                        Tab::Comments,
                        t!("review.tab_comments", count = total),
                    );
                    ui.selectable_value(
                        &mut state.tab,
                        Tab::Moments,
                        t!("review.tab_moments", count = moment_count),
                    );
                    if state.tab == Tab::Comments && total > 0 {
                        ui.weak(t!("review.counts", open = open_count, total = total));
                    }
                });
                let footer = ui.spacing().interact_size.y * 2.5;
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - footer).max(120.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match state.tab {
                        Tab::Comments => {
                            comments(ui, state, &mut review, &editor, timeline, fps, &mut seek)
                        }
                        Tab::Moments => moments(ui, &review, &editor, timeline, fps, &mut seek),
                    });
                ui.separator();
                if editor.project_path.is_none() && !review.is_empty() {
                    ui.colored_label(theme::ACCENT, t!("review.unsaved_project"));
                }
                if let Some(error) = review.error() {
                    ui.colored_label(theme::ERROR, t!("review.file_error", error = error));
                }
                ui.weak(t!("review.handover"));
            });
        });
    if !open {
        set_open(ctx, false);
    }
    seek
}

fn composer(
    ui: &mut egui::Ui,
    state: &mut PanelState,
    review: &mut vv_review::Review,
    editor: &Editor,
    timeline: TimelineId,
    fps: f64,
) {
    let selected: Vec<ClipId> = editor.selected.iter().map(|(_, id)| *id).collect();
    if state.target == Target::Clips && selected.is_empty() {
        state.target = Target::Frame;
    }
    if state.editing.is_none() {
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("review.on"));
            ui.selectable_value(
                &mut state.target,
                Target::Frame,
                t!("review.target_frame", time = timecode(editor.playhead, fps)),
            );
            ui.add_enabled_ui(!selected.is_empty(), |ui| {
                ui.selectable_value(
                    &mut state.target,
                    Target::Clips,
                    t!("review.target_clips", count = selected.len()),
                );
            });
            ui.selectable_value(
                &mut state.target,
                Target::Timeline,
                t!("review.target_timeline"),
            );
        });
    }
    ui.horizontal_wrapped(|ui| {
        for kind in Kind::ALL {
            let on = state.kind == kind;
            let text = RichText::new(kind_label(kind)).color(if on {
                Color32::WHITE
            } else {
                kind_color(kind)
            });
            let button = egui::Button::new(text)
                .fill(if on {
                    kind_color(kind).gamma_multiply(0.75)
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(egui::Stroke::new(1.0, kind_color(kind)));
            if ui.add(button).clicked() {
                state.kind = kind;
            }
        }
    });
    let edit = ui.add(
        egui::TextEdit::multiline(&mut state.text)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text(t!("review.text_hint")),
    );
    if std::mem::take(&mut state.focus_composer) {
        edit.request_focus();
    }
    let submit_key =
        edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command);
    if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        edit.surrender_focus();
    }
    let mut submit = submit_key;
    ui.horizontal(|ui| {
        ui.weak(t!("review.save_hint"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if state.editing.is_some() {
                t!("review.save_edit")
            } else {
                t!("review.save")
            };
            submit |= ui
                .add_enabled(
                    !state.text.trim().is_empty(),
                    egui::Button::new(label).fill(theme::ACCENT_FILL),
                )
                .clicked();
            if state.editing.is_some() && ui.button(t!("review.cancel_edit")).clicked() {
                state.editing = None;
                state.text.clear();
            }
        });
    });
    let text = state.text.trim().to_owned();
    if !submit || text.is_empty() {
        return;
    }
    match state.editing.take() {
        Some(id) => {
            review.edit_comment(id, state.kind, text);
        }
        None => {
            let anchor = match state.target {
                Target::Frame => vv_review::frame_anchor(editor.project, timeline, editor.playhead),
                Target::Clips => vv_review::clip_anchor(selected),
                Target::Timeline => Anchor::Timeline,
            };
            review.add_comment(timeline.raw(), anchor, state.kind, text, Author::User);
        }
    }
    state.text.clear();
    edit.surrender_focus();
}

/// Whole timeline first, then by frame, the cut-out ones last.
fn order(position: Position) -> (u8, FrameIdx) {
    match position {
        Position::Whole => (0, 0),
        Position::At { start, .. } => (1, start),
        Position::Gone => (2, 0),
    }
}

/// The clickable place of a comment or moment.
fn place_button(ui: &mut egui::Ui, position: Position, fps: f64, seek: &mut Option<FrameIdx>) {
    match position {
        Position::Whole => {
            ui.weak(t!("review.whole_timeline"));
        }
        Position::Gone => {
            ui.colored_label(theme::ERROR, t!("review.gone"))
                .on_hover_text(t!("review.gone_hint"));
        }
        Position::At { start, end } => {
            let label = if end > start + 1 {
                format!("{} – {}", timecode(start, fps), timecode(end, fps))
            } else {
                timecode(start, fps)
            };
            if ui.link(label).clicked() {
                *seek = Some(start);
            }
        }
    }
}

fn comments(
    ui: &mut egui::Ui,
    state: &mut PanelState,
    review: &mut vv_review::Review,
    editor: &Editor,
    timeline: TimelineId,
    fps: f64,
    seek: &mut Option<FrameIdx>,
) {
    ui.checkbox(&mut state.show_done, t!("review.show_done"));
    let mut shown: Vec<(Position, Comment)> = review
        .comments
        .iter()
        .filter(|c| c.timeline == timeline.raw())
        .filter(|c| state.show_done || c.status == Status::Open)
        .map(|c| {
            (
                vv_review::resolve(editor.project, c.timeline, &c.anchor),
                c.clone(),
            )
        })
        .collect();
    if shown.is_empty() {
        ui.weak(t!("review.no_comments"));
        return;
    }
    shown.sort_by_key(|(position, c)| (order(*position), c.id));

    enum Action {
        Reply(u64, String),
        Edit(Comment),
        SetStatus(u64, Status),
        Delete(u64),
    }
    let mut action = None;
    for (position, comment) in &shown {
        let under_playhead = position.contains(editor.playhead);
        let stroke = if under_playhead {
            egui::Stroke::new(1.5, theme::ACCENT)
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        let frame = egui::Frame::group(ui.style())
            .stroke(stroke)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let done = comment.status == Status::Done;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(kind_label(comment.kind))
                            .color(kind_color(comment.kind))
                            .strong(),
                    );
                    place_button(ui, *position, fps, seek);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if done {
                            ui.colored_label(kind_color(Kind::Like), t!("review.done"));
                        } else {
                            ui.weak(t!("review.open"));
                        }
                    });
                });
                for (i, message) in comment.thread.iter().enumerate() {
                    let (who, color) = match message.author {
                        Author::User => (t!("review.you"), ui.visuals().text_color()),
                        Author::Agent => (t!("review.agent"), theme::ACCENT),
                    };
                    if i == 0 && message.author == Author::User {
                        ui.label(&message.text);
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("{who}:")).color(color).strong());
                            ui.label(&message.text);
                        });
                    }
                }
                match &mut state.replying {
                    Some((id, text)) if *id == comment.id => {
                        let reply = ui.add(
                            egui::TextEdit::multiline(text)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        let send_key = reply.has_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command);
                        if (ui.button(t!("review.send_reply")).clicked() || send_key)
                            && !text.trim().is_empty()
                        {
                            action = Some(Action::Reply(comment.id, text.trim().to_owned()));
                        }
                    }
                    _ => {}
                }
                ui.horizontal(|ui| {
                    if ui.small_button(t!("review.reply")).clicked() {
                        state.replying = Some((comment.id, String::new()));
                    }
                    let is_users = comment
                        .thread
                        .first()
                        .is_some_and(|m| m.author == Author::User);
                    if is_users && ui.small_button(t!("review.edit")).clicked() {
                        action = Some(Action::Edit(comment.clone()));
                    }
                    let (label, status) = if done {
                        (t!("review.reopen"), Status::Open)
                    } else {
                        (t!("review.mark_done"), Status::Done)
                    };
                    if ui.small_button(label).clicked() {
                        action = Some(Action::SetStatus(comment.id, status));
                    }
                    let armed = state.confirm_delete == Some(comment.id);
                    let delete = if armed {
                        t!("review.delete_confirm")
                    } else {
                        t!("review.delete")
                    };
                    if ui.small_button(delete).clicked() {
                        if armed {
                            action = Some(Action::Delete(comment.id));
                        } else {
                            state.confirm_delete = Some(comment.id);
                        }
                    }
                });
            });
        if state.reveal == Some(comment.id) {
            frame.response.scroll_to_me(Some(egui::Align::Center));
            state.reveal = None;
        }
    }
    match action {
        Some(Action::Reply(id, text)) => {
            review.reply(id, Author::User, Some(text), None);
            state.replying = None;
        }
        Some(Action::Edit(comment)) => {
            state.editing = Some(comment.id);
            state.kind = comment.kind;
            state.text = comment.text().to_owned();
            state.focus_composer = true;
        }
        Some(Action::SetStatus(id, status)) => {
            review.reply(id, Author::User, None, Some(status));
        }
        Some(Action::Delete(id)) => {
            review.delete_comment(id);
            state.confirm_delete = None;
            if state.editing == Some(id) {
                state.editing = None;
                state.text.clear();
            }
        }
        None => {}
    }
}

fn moments(
    ui: &mut egui::Ui,
    review: &vv_review::Review,
    editor: &Editor,
    timeline: TimelineId,
    fps: f64,
    seek: &mut Option<FrameIdx>,
) {
    let mut shown: Vec<(Position, &vv_review::Annotation)> = review
        .annotations
        .iter()
        .filter(|a| a.timeline == timeline.raw())
        .map(|a| (vv_review::resolve(editor.project, a.timeline, &a.anchor), a))
        .collect();
    if shown.is_empty() {
        ui.weak(t!("review.no_moments"));
        return;
    }
    shown.sort_by_key(|(position, a)| (order(*position), a.id));
    for (position, annotation) in shown {
        let active = position.contains(editor.playhead);
        let stroke = if active {
            egui::Stroke::new(1.5, theme::ACCENT)
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        egui::Frame::group(ui.style())
            .stroke(stroke)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&annotation.title).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        place_button(ui, position, fps, seek);
                    });
                });
                if !annotation.what.is_empty() {
                    ui.label(&annotation.what);
                }
                if !annotation.why.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t!("review.why")).strong());
                        ui.label(&annotation.why);
                    });
                }
            });
    }
}

/// Pins of the comments in the marker lane: colored by kind, grey once
/// addressed. A click opens the comment in the panel and moves the
/// playhead there.
pub(crate) fn draw_pins(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    lane: egui::Rect,
    origin_x: f32,
    px_per_frame: f32,
    project: &Project,
    timeline: TimelineId,
) -> Option<FrameIdx> {
    const SIZE: f32 = 7.0;
    let review = vv_review::current();
    let mut seek = None;
    for comment in review
        .comments
        .iter()
        .filter(|c| c.timeline == timeline.raw())
    {
        let Position::At { start, .. } =
            vv_review::resolve(project, comment.timeline, &comment.anchor)
        else {
            continue;
        };
        let x = origin_x + start as f32 * px_per_frame;
        if x < lane.left() - SIZE || x > lane.right() + SIZE {
            continue;
        }
        let color = if comment.status == Status::Done {
            Color32::GRAY
        } else {
            kind_color(comment.kind)
        };
        // A small speech bubble with its tail on the frame.
        let body = egui::Rect::from_min_size(
            egui::pos2(x, lane.top() + 1.0),
            egui::vec2(SIZE * 1.4, SIZE),
        );
        painter.rect_filled(body, 2.0, color);
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(x, body.bottom() - 1.0),
                egui::pos2(x + 3.5, body.bottom() - 1.0),
                egui::pos2(x, body.bottom() + 3.0),
            ],
            color,
            egui::Stroke::NONE,
        ));
        let response = ui
            .interact(
                body.expand(2.0),
                ui.id().with(("review_pin", comment.id)),
                egui::Sense::click(),
            )
            .on_hover_text(format!("{} · {}", kind_label(comment.kind), comment.text()));
        if response.clicked() {
            set_open(ui.ctx(), true);
            with_state(|s| {
                s.tab = Tab::Comments;
                s.reveal = Some(comment.id);
                if comment.status == Status::Done {
                    s.show_done = true;
                }
            });
            seek = Some(start);
        }
    }
    seek
}
