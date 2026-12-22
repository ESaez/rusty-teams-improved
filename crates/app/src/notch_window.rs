//! Windows of the side notch (model in `state::notify::side_notch`): the notch at the right
//! screen edge with a face per chat with new messages, and the chat popover a click on a
//! face opens next to it.

#[cfg(target_os = "linux")]
use std::sync::atomic::Ordering;
use std::time::Duration;

use app_ui_kit::layout::ISLAND_GAP;
use app_ui_kit::widgets::Unread;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app_state::{AppEvent, AppState, Selection};
use crate::i18n::tr;
#[cfg(target_os = "linux")]
use crate::notify::LAYER_SHELL_REFUSED;
use crate::notify::NotificationCenter;
use crate::notify::layout::Slot;
use crate::notify::platform::{self, WorkArea};
use crate::notify::rules::Corner as ToastCorner;
use crate::notify::side_notch::{
    BODY_RADIUS, EAR_RADIUS, FACE_SIZE, FaceClick, MAX_FACES, NOTCH_WIDTH, NotchEntry, body_height,
    face_centre, face_click, notch_entries, notch_height, notch_slot, popover_slot,
};
use crate::theme;
use crate::views::avatar::spec_avatar;
use crate::views::chat_pop_out::pop_out_window;
use crate::views::conversation::{ConversationView, hosted_conversation};
use crate::views::widgets::{Corner, corner_badge, count_badge, dot};
use app_viewers::views::image_viewer_host::ImageViewerHost;

/// `TEAMS_DEMO_NOTCH=1` turns the notch on in the demo; `open` also opens the first chat.
const DEMO_ENV: &str = "TEAMS_DEMO_NOTCH";
const POPOVER_RADIUS: f32 = 12.;
/// Past the selection ring, which is 3 px outside the face: the badge overhangs the face by 4.
const BADGE_OVERHANG: f32 = 1.;
/// Width of `border_2`, the ring round the face whose chat is open.
const SELECTED_RING: f32 = 2.;
/// How often the notch checks what no event reports: a scheduled pause, the screen, a call
/// in another org.
const RECHECK: Duration = Duration::from_secs(30);

struct NotchWindow {
    handle: AnyWindowHandle,
    area: WorkArea,
    slot: Slot,
}

struct Popover {
    chat_id: String,
    /// `None` while the window opens.
    handle: Option<AnyWindowHandle>,
}

/// Keeps the notch window in step with the unread chats of the org the main window shows.
pub struct SideNotch {
    center: Entity<NotificationCenter>,
    app: Entity<AppState>,
    enabled: bool,
    /// Do not disturb, paused notifications or a shared screen.
    quiet: bool,
    toast_corner: ToastCorner,
    entries: Vec<NotchEntry>,
    window: Option<NotchWindow>,
    opening: bool,
    popover: Option<Popover>,
    /// What the diagnostics log last said about the notch, so it says each change once.
    status: &'static str,
    demo_open: bool,
    app_subscription: Subscription,
    _center_observation: Subscription,
}

impl SideNotch {
    pub fn new(center: Entity<NotificationCenter>, cx: &mut Context<Self>) -> Self {
        let app = center.read(cx).app().clone();
        let demo = std::env::var(DEMO_ENV)
            .ok()
            .filter(|_| app.read(cx).mode.demo);
        if demo.is_some() && !center.read(cx).settings().side_notch {
            center.update(cx, |center, cx| {
                center.update_settings(cx, |settings| settings.side_notch = true)
            });
        }
        // The center notifies on every toast frame: only its setting and org matter here.
        let center_observation = cx.observe(&center, |this, center, cx| {
            let center = center.read(cx);
            let settings = center.settings();
            if settings.side_notch != this.enabled
                || settings.corner != this.toast_corner
                || *center.app() != this.app
                || (this.enabled && center.side_notch_quiet(cx) != this.quiet)
            {
                this.sync(cx);
            }
        });
        let app_subscription = Self::watch(&app, cx);
        let notch = cx.weak_entity();
        cx.defer(move |cx| {
            notch.update(cx, |this, cx| this.sync(cx)).ok();
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RECHECK).await;
                let synced = this.update(cx, |this, cx| {
                    if this.enabled {
                        this.sync(cx);
                    }
                });
                if synced.is_err() {
                    break;
                }
            }
        })
        .detach();
        SideNotch {
            center,
            app,
            enabled: false,
            quiet: false,
            toast_corner: ToastCorner::default(),
            entries: Vec::new(),
            window: None,
            opening: false,
            popover: None,
            status: "",
            demo_open: demo.as_deref() == Some("open"),
            app_subscription,
            _center_observation: center_observation,
        }
    }

    fn watch(app: &Entity<AppState>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(app, |this, _, event: &AppEvent, cx| match event {
            // Unread chats and names; presence, a pause and a shared screen for `quiet`.
            AppEvent::Sidebar
            | AppEvent::Directory
            | AppEvent::Status
            | AppEvent::Refresh
            | AppEvent::Call
            // The main window may show the popover's chat now.
            | AppEvent::Selection => this.sync(cx),
            AppEvent::Images(_) => cx.notify(),
            _ => {}
        })
    }

    fn entries(&self) -> &[NotchEntry] {
        &self.entries
    }

    fn open_chat(&self) -> Option<&str> {
        self.popover
            .as_ref()
            .map(|popover| popover.chat_id.as_str())
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let (enabled, quiet, toast_corner, app) = {
            let center = self.center.read(cx);
            let settings = center.settings();
            let quiet = settings.side_notch && center.side_notch_quiet(cx);
            (
                settings.side_notch,
                quiet,
                settings.corner,
                center.app().clone(),
            )
        };
        if app != self.app {
            self.close_popover(cx);
            self.app_subscription = Self::watch(&app, cx);
            self.app = app;
        }
        self.close_popover_shown_elsewhere(cx);
        self.enabled = enabled;
        self.quiet = quiet;
        self.toast_corner = toast_corner;
        let layer_shell = layer_shell_usable(cx);
        let entries = if enabled && !quiet && layer_shell {
            let state = self.app.read(cx);
            notch_entries(
                &state.sidebar,
                &state.directory,
                self.open_chat(),
                MAX_FACES,
            )
        } else {
            Vec::new()
        };
        let status = match () {
            _ if !enabled => "off",
            _ if quiet => "hidden: do not disturb, paused notifications or a shared screen",
            _ if !layer_shell => "hidden: the compositor has no layer shell",
            _ if entries.is_empty() => "hidden: no unread chats",
            _ => "shown",
        };
        if status != self.status {
            log::info!("side notch {status}");
            self.status = status;
        }
        if entries != self.entries {
            self.entries = entries;
            cx.notify();
        }
        if self.entries.is_empty() {
            self.close_popover(cx);
            if let Some(window) = self.window.take() {
                remove_window(window.handle, cx);
            }
            return;
        }
        self.ensure_window(cx);
    }

    /// The notch window is opened at its size and place: a new face opens a taller one in its
    /// place, as does a change of screen or toast corner.
    fn ensure_window(&mut self, cx: &mut Context<Self>) {
        let area = screen_area(cx);
        let slot = notch_slot(area, self.entries.len(), self.toast_corner);
        let fits = self
            .window
            .as_ref()
            .is_some_and(|window| window.slot == slot && window_is_open(window.handle, cx));
        if fits || self.opening {
            return;
        }
        self.opening = true;
        log::info!(
            "side notch opens with {} faces at {slot:?} in {area:?}",
            self.entries.len()
        );
        let notch = cx.entity();
        open_window(
            notch_options(slot, area, cx),
            cx,
            move |window, cx| cx.new(|cx| NotchView::new(notch, window, cx)),
            move |this, opened, cx| {
                this.opening = false;
                let Some(handle) = opened else {
                    return;
                };
                prepare(handle, false, cx);
                let replaced = this.window.replace(NotchWindow { handle, area, slot });
                // An open popover stays where it is: moving it would interrupt typing.
                if let Some(replaced) = replaced {
                    remove_window(replaced.handle, cx);
                }
                if std::mem::take(&mut this.demo_open)
                    && let Some(first) = this.entries.first().map(|entry| entry.chat_id.clone())
                {
                    this.toggle(&first, cx);
                }
                // The faces may have changed while the window opened.
                this.sync(cx);
            },
        );
    }

    /// Opens the chat's popover next to its face; a second click on the face closes it. A chat
    /// with a window already (its pop-out, the main window) is brought to the front instead.
    fn toggle(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        let click = self.click_on(chat_id, self.open_chat(), cx);
        self.close_popover(cx);
        match click {
            FaceClick::ClosePopover => {}
            FaceClick::ShowPopOut => {
                if let Some(handle) = pop_out_window(chat_id, cx) {
                    handle
                        .update(cx, |_, window, _| window.activate_window())
                        .ok();
                    // The notch takes clicks while another app is active (macOS).
                    cx.activate(true);
                }
            }
            FaceClick::ShowMainWindow => {
                // Selecting the chat again leaves a page such as Mentions for the chat.
                let selection = Selection::Chat(chat_id.to_owned());
                self.app.update(cx, |state, cx| state.select(selection, cx));
                crate::main_window::show(cx);
            }
            FaceClick::OpenPopover => {
                self.open_popover(chat_id, cx);
                return;
            }
        }
        self.sync(cx);
    }

    fn click_on(&self, chat_id: &str, open_popover: Option<&str>, cx: &App) -> FaceClick {
        face_click(
            chat_id,
            open_popover,
            pop_out_window(chat_id, cx).is_some(),
            self.main_window_chat(cx).as_deref(),
        )
    }

    /// Closes the popover, which saves its draft, once another window shows its chat: each chat
    /// has one composer.
    fn close_popover_shown_elsewhere(&mut self, cx: &mut Context<Self>) {
        let elsewhere = self
            .open_chat()
            .is_some_and(|chat_id| self.click_on(chat_id, None, cx) != FaceClick::OpenPopover);
        if elsewhere {
            self.close_popover(cx);
        }
    }

    /// The chat the open main window shows, which belongs to the notch's org.
    fn main_window_chat(&self, cx: &App) -> Option<String> {
        crate::main_window::current(cx)?;
        match &self.app.read(cx).selection {
            Some(Selection::Chat(chat_id)) => Some(chat_id.clone()),
            _ => None,
        }
    }

    fn open_popover(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.chat_id == chat_id)
        else {
            return;
        };
        let Some(notch) = self.window.as_ref() else {
            return;
        };
        let slot = popover_slot(notch.area, notch.slot, index);
        let options = popover_options(slot, notch.area, cx);
        self.popover = Some(Popover {
            chat_id: chat_id.to_owned(),
            handle: None,
        });
        cx.notify();
        let (app, chat, owner) = (self.app.clone(), chat_id.to_owned(), cx.weak_entity());
        let title = self.entries[index].title.clone();
        let opened_chat = chat.clone();
        open_window(
            options,
            cx,
            move |window, cx| {
                cx.new(|cx| NotchPopoverView::new(app, chat, &title, owner, window, cx))
            },
            move |this, opened, cx| {
                let waiting = this.popover.as_ref().is_some_and(|popover| {
                    popover.chat_id == opened_chat && popover.handle.is_none()
                });
                match opened {
                    Some(handle) if waiting => {
                        if let Some(popover) = this.popover.as_mut() {
                            popover.handle = Some(handle);
                        }
                        prepare(handle, true, cx);
                    }
                    // Closed or replaced by another face while it opened.
                    Some(handle) => remove_window(handle, cx),
                    None if waiting => this.popover = None,
                    None => {}
                }
                cx.notify();
            },
        );
        // The chat open before may have been read: its face goes.
        self.sync(cx);
    }

    fn close_popover(&mut self, cx: &mut Context<Self>) {
        if let Some(popover) = self.popover.take() {
            if let Some(handle) = popover.handle {
                remove_window(handle, cx);
            }
            cx.notify();
        }
    }

    /// The popover closed itself (close button, back to the main window, the desktop).
    fn popover_closed(&mut self, window_id: WindowId, cx: &mut Context<Self>) {
        let closed = self
            .popover
            .as_ref()
            .and_then(|popover| popover.handle)
            .is_some_and(|handle| handle.window_id() == window_id);
        if closed {
            self.popover = None;
            cx.notify();
            self.sync(cx);
        }
    }
}

/// The primary display in logical pixels, less the taskbar or Dock where the platform reports
/// them: the notch keeps to its right edge.
fn screen_area(cx: &App) -> WorkArea {
    let bounds = cx
        .primary_display()
        .map(|display| display.visible_bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.))));
    WorkArea {
        left: f32::from(bounds.origin.x) as i32,
        top: f32::from(bounds.origin.y) as i32,
        right: f32::from(bounds.origin.x + bounds.size.width) as i32,
        bottom: f32::from(bounds.origin.y + bounds.size.height) as i32,
        scale: 1.,
    }
}

fn slot_options(slot: Slot, area: WorkArea, focus: bool) -> WindowOptions {
    let scale = area.scale;
    let bounds = Bounds::new(
        point(px(slot.x as f32 / scale), px(slot.y as f32 / scale)),
        size(
            px(slot.width as f32 / scale),
            px(slot.height as f32 / scale),
        ),
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus,
        show: true,
        kind: WindowKind::PopUp,
        // Linux: with server decorations KWin puts a title bar on the popup.
        window_decorations: Some(WindowDecorations::Client),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// The notch never takes the keyboard. On Wayland it is a layer surface on the right edge,
/// centred by the compositor.
fn notch_options(slot: Slot, area: WorkArea, cx: &App) -> WindowOptions {
    #[allow(unused_mut)]
    let mut options = slot_options(slot, area, false);
    #[cfg(target_os = "linux")]
    {
        use gpui_kit::layer_shell::KeyboardInteractivity;
        layered(&mut options, 0., KeyboardInteractivity::None, cx);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cx;
    options
}

/// The popover takes the keyboard for the composer. On X11 a pop-up window cannot be focused,
/// so it opens as a floating window there.
fn popover_options(slot: Slot, area: WorkArea, cx: &App) -> WindowOptions {
    #[allow(unused_mut)]
    let mut options = slot_options(slot, area, true);
    #[cfg(target_os = "linux")]
    {
        use gpui_kit::layer_shell::KeyboardInteractivity;
        options.kind = WindowKind::Floating;
        let gap = NOTCH_WIDTH + crate::notify::side_notch::POPOVER_GAP;
        layered(&mut options, gap, KeyboardInteractivity::OnDemand, cx);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cx;
    options
}

/// On Wayland, turns `options` into a layer surface `right` pixels from the right edge. A
/// client cannot place a plain Wayland window, so there is no fallback: without layer shell
/// (GNOME, Niri) the notch stays closed, see [`layer_shell_usable`].
#[cfg(target_os = "linux")]
fn layered(
    options: &mut WindowOptions,
    right: f32,
    keyboard: gpui_kit::layer_shell::KeyboardInteractivity,
    cx: &App,
) {
    use gpui_kit::layer_shell::{Anchor, Layer, LayerShellOptions};

    if cx.compositor_name() != "Wayland" {
        return;
    }
    options.kind = WindowKind::LayerShell(LayerShellOptions {
        namespace: "rusty-teams-side-notch".to_owned(),
        layer: Layer::Overlay,
        // Anchored to one edge only, the compositor centres the surface along it.
        anchor: Anchor::RIGHT,
        margin: Some((px(0.), px(right), px(0.), px(0.))),
        keyboard_interactivity: keyboard,
        ..Default::default()
    });
}

/// False on a Wayland compositor that refused a layer surface (the toasts' or the notch's).
fn layer_shell_usable(cx: &App) -> bool {
    #[cfg(target_os = "linux")]
    {
        cx.compositor_name() != "Wayland" || !LAYER_SHELL_REFUSED.load(Ordering::Relaxed)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cx;
        true
    }
}

/// Opens a window outside the current update (`open_window` draws right away, and the views
/// read the notch while drawing).
fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut Context<SideNotch>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    opened: impl FnOnce(&mut SideNotch, Option<AnyWindowHandle>, &mut Context<SideNotch>) + 'static,
) {
    #[cfg(target_os = "linux")]
    let layered = matches!(options.kind, WindowKind::LayerShell(_));
    let notch = cx.weak_entity();
    cx.defer(move |cx| {
        let handle = cx
            .open_window(options, move |window, cx| {
                let view = build(window, cx);
                cx.new(|cx| {
                    base::Root::new(view, window, cx)
                        .content_sized()
                        .bg(transparent_black())
                })
            })
            .inspect_err(|error| log::warn!("side notch window did not open: {error:#}"))
            .ok()
            .map(AnyWindowHandle::from);
        #[cfg(target_os = "linux")]
        if layered && handle.is_none() {
            LAYER_SHELL_REFUSED.store(true, Ordering::Relaxed);
        }
        let kept = notch.update(cx, |this, cx| opened(this, handle, cx));
        if kept.is_err()
            && let Some(handle) = handle
        {
            remove_window(handle, cx);
        }
    });
}

/// Keeps the window out of the taskbar (Windows); the popover may then take the keyboard.
fn prepare(handle: AnyWindowHandle, activatable: bool, cx: &mut App) {
    handle
        .update(cx, |_, window, _| {
            if let Some(native) = platform::native_handle(window) {
                platform::prepare_toast_window(native);
                if activatable {
                    platform::set_activatable(native, true);
                }
            }
            if activatable {
                window.activate_window();
            }
        })
        .ok();
}

/// Deferred: a window cannot be updated from inside its own update, which a click on the
/// notch is, and closing the last face's popover from there removes the notch itself.
fn remove_window(handle: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    });
}

fn window_is_open(handle: AnyWindowHandle, cx: &App) -> bool {
    cx.windows()
        .iter()
        .any(|window| window.window_id() == handle.window_id())
}

/// The black strip on the screen edge with a face per chat with new messages.
pub struct NotchView {
    notch: Entity<SideNotch>,
    _observation: Subscription,
}

impl NotchView {
    fn new(notch: Entity<SideNotch>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title(&tr("notify.side_notch_title"));
        // The window is wider than the notch's shape: its shadow would outline the ears.
        #[cfg(target_os = "macos")]
        platform::remove_window_shadow(window);
        let observation = cx.observe(&notch, |_, _, cx| cx.notify());
        NotchView {
            notch,
            _observation: observation,
        }
    }

    fn face(&self, index: usize, entry: &NotchEntry, selected: bool, cx: &App) -> impl IntoElement {
        let directory = &self.notch.read(cx).app.read(cx).directory;
        let badge = match entry.unread {
            Unread::Count(count) => Some(count_badge(count, false)),
            Unread::Dot => Some(dot(10.)),
            Unread::None | Unread::Silent => None,
        };
        let notch = self.notch.clone();
        let chat_id = entry.chat_id.clone();
        // The ring round the face whose chat is open, with a pixel of air between them.
        let ring = FACE_SIZE + 2. * (SELECTED_RING + 1.);
        div()
            .id(("side-notch-face", index))
            .absolute()
            .left(px((NOTCH_WIDTH - ring) / 2.))
            .top(px(face_centre(index) - ring / 2.))
            .size(px(ring))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(if selected {
                theme::accent()
            } else {
                transparent_black()
            })
            .cursor_pointer()
            .child(spec_avatar(
                directory,
                &entry.avatar,
                FACE_SIZE,
                notch_fill(),
            ))
            .when(!selected, |face| face.hover(|face| face.opacity(0.85)))
            .children(
                badge.map(|badge| corner_badge(Corner::TopRight, BADGE_OVERHANG).child(badge)),
            )
            .on_click(move |_, _, cx| {
                notch.update(cx, |notch, cx| notch.toggle(&chat_id, cx));
            })
    }
}

/// The notch is the colour of a display notch in either theme.
fn notch_fill() -> Hsla {
    hsla(0., 0., 0., 1.)
}

/// Body with rounded left corners, joined to the screen edge above and below by concave ears.
fn notch_shape(faces: usize) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let origin = bounds.origin;
            let at = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
            let width = f32::from(bounds.size.width);
            let (ear, radius) = (EAR_RADIUS, BODY_RADIUS);
            let top = ear;
            let bottom = ear + body_height(faces);
            let height = notch_height(faces);
            let mut builder = PathBuilder::fill();
            builder.move_to(at(width, 0.));
            builder.curve_to(at(width - ear, top), at(width, top));
            builder.line_to(at(radius, top));
            builder.curve_to(at(0., top + radius), at(0., top));
            builder.line_to(at(0., bottom - radius));
            builder.curve_to(at(radius, bottom), at(0., bottom));
            builder.line_to(at(width - ear, bottom));
            builder.curve_to(at(width, height), at(width, bottom));
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, notch_fill());
            }
        },
    )
    .absolute()
    .inset_0()
}

impl Render for NotchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notch = self.notch.read(cx);
        let selected = notch.open_chat().map(str::to_owned);
        let entries = notch.entries().to_vec();
        let faces = entries.len().max(1);
        div()
            .id("side-notch")
            .relative()
            .w(px(NOTCH_WIDTH))
            .h(px(notch_height(faces)))
            .child(notch_shape(faces))
            .children(entries.iter().enumerate().map(|(index, entry)| {
                let selected = selected.as_deref() == Some(entry.chat_id.as_str());
                self.face(index, entry, selected, cx)
            }))
    }
}

/// A chat with its composer in a small window next to the notch.
pub struct NotchPopoverView {
    conversation: Entity<ConversationView>,
    image_viewer: Entity<ImageViewerHost>,
    focus: FocusHandle,
}

impl NotchPopoverView {
    fn new(
        app: Entity<AppState>,
        chat_id: String,
        title: &str,
        notch: WeakEntity<SideNotch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Where the platform lists the popover (a floating window on X11), it goes by the chat.
        window.set_window_title(title);
        let window_id = window.window_handle().window_id();
        cx.on_release(move |this: &mut Self, cx| {
            // The notch closes the popover on its own too (do not disturb, another org).
            this.conversation
                .update(cx, |conversation, cx| conversation.save_draft_now(cx));
            notch
                .update(cx, |notch, cx| notch.popover_closed(window_id, cx))
                .ok();
        })
        .detach();
        let viewer_app = app.clone();
        let conversation =
            cx.new(|cx| ConversationView::in_popover(app, Selection::Chat(chat_id), window, cx));
        // After the image viewer closes, focus comes back here so keys keep working.
        let focus = cx.focus_handle();
        let image_viewer =
            cx.new(|cx| ImageViewerHost::new(viewer_app, Some(focus.clone()), false, window, cx));
        let composer_owner = conversation.clone();
        cx.defer_in(window, move |_, window, cx| {
            composer_owner.update(cx, |conversation, cx| {
                conversation.focus_composer(window, cx)
            });
        });
        NotchPopoverView {
            conversation,
            image_viewer,
            focus,
        }
    }
}

impl Render for NotchPopoverView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("side-notch-popover")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .p(px(ISLAND_GAP))
            .rounded(px(POPOVER_RADIUS))
            .overflow_hidden()
            .bg(theme::background())
            .child(hosted_conversation(self.conversation.clone(), cx))
            .child(self.image_viewer.clone())
    }
}
