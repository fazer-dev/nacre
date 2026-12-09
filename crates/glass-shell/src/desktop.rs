//! Desktop state machine: windows, dock, launcher, top bar. Input-driven, time supplied by caller.
use crate::media;
use glass_ui::anim::{lerp, Spring, SPRING_HOVER, SPRING_POP, SPRING_SMOOTH};
use glass_ui::canvas::Canvas;
use glass_ui::icons::{app_icon, Icon};
use glass_ui::tokens::{Tokens, ACCENTS};
use glass_ui::{Rect, Settings, Ui};
use tiny_skia::*;

#[path = "taskbar.rs"]
mod taskbar;
pub use taskbar::{bar_margin, clock_strings, clock_text};
#[path = "taskman_ui.rs"]
pub(crate) mod taskman_ui;
pub use taskman_ui::{Sort, TaskState, TABS as TASK_TABS};
#[path = "peek.rs"]
mod peek;
#[path = "tray_ui.rs"]
pub mod tray_ui;
#[path = "bt_ui.rs"]
pub mod bt_ui;
#[path = "settings_pages.rs"]
mod settings_pages;
#[path = "settings_ui.rs"]
mod settings_ui;
pub use settings_ui::{preset_matches, row_h as settings_row_h, sidebar_pos, SearchEntry, PRESETS, SET_SIDEBAR_W};
pub use settings_pages::*;
#[path = "screens.rs"]
mod screens;
pub use screens::confine;
#[path = "monitors_ui.rs"]
mod monitors_ui;
pub use monitors_ui::snap_screen;
#[path = "iconload.rs"]
pub mod iconload;
#[path = "fullscreen.rs"]
mod fullscreen;
pub use fullscreen::{ClientImage, ExtPopup, ImageSrc, PopupImg};
#[path = "extras.rs"]
mod extras;
pub use extras::{month_at, month_grid, HistItem, Osd, OsdKind};
#[path = "menus.rs"]
mod menus;
pub use menus::{CtxAct, CtxMenu, SNAP_DELAY_MS, SNAP_LAYOUTS};
#[path = "panels.rs"]
mod panels;
#[path = "widgets.rs"]
pub(crate) mod widgets;
#[path = "desktops.rs"]
mod desktops;
#[path = "notes.rs"]
pub mod notes;
#[path = "graphics_ui.rs"]
mod graphics_ui;
#[path = "sounds_ui.rs"]
mod sounds_ui;
#[path = "spotlight.rs"]
pub mod spotlight;
#[path = "bar_items.rs"]
pub mod bar_items;
#[path = "electric_ui.rs"]
pub mod electric_ui;
#[path = "printers_ui.rs"]
pub mod printers_ui;
#[path = "updates_ui.rs"]
pub mod updates_ui;
#[path = "nav.rs"]
mod nav;
#[path = "media_ui.rs"]
mod media_ui;
#[path = "emoji_ui.rs"]
pub mod emoji_picker;
#[path = "drives_ui.rs"]
pub mod drives_ui;
#[path = "audio_ui.rs"]
pub mod audio_ui;
#[path = "clip_ui.rs"]
pub mod clip_ui;
#[path = "drag_fx.rs"]
pub mod drag_fx;
#[path = "notify_ui.rs"]
pub mod notify_ui;
#[path = "power_ui.rs"]
pub mod power_ui;
#[path = "shortcut_actions.rs"]
mod shortcut_actions;
#[path = "power.rs"]
pub mod power;
#[path = "shortcuts_ui.rs"]
pub mod shortcuts;
#[path = "occlusion.rs"]
pub mod occlusion;
#[path = "lock.rs"]
pub(crate) mod lock;
#[path = "polkit_ui.rs"]
mod polkit_ui;
#[path = "share_ui.rs"]
mod share_ui;
#[path = "fonts_ui.rs"]
pub(crate) mod fonts_ui;
#[path = "wallpaper_ui.rs"]
pub(crate) mod wallpaper_ui;
#[path = "themes_ui.rs"]
pub mod themes_ui;
#[path = "net_ui.rs"]
pub mod net_ui;
#[path = "login_ui.rs"]
mod login_ui;
#[path = "frames_ui.rs"]
mod frames_ui;
#[path = "snip_ui.rs"]
mod snip_ui;
#[path = "home_ui.rs"]
mod home_ui;
#[path = "cursor_ui.rs"]
pub mod cursor_ui;
pub use wallpaper_ui::{AddPicker, CropEditor};
pub use polkit_ui::PolkitDialog;
#[path = "boxes.rs"]
pub mod boxes;
#[path = "accounts_ui.rs"]
pub mod accounts_ui;
pub use lock::LockState;
pub use desktops::DeskOsd;
pub use widgets::{Grab, Placed, Registry, Stats, Widget, WidgetAction, WidgetCtx, WidgetLayer};
pub use panels::QsLayout;
use crate::services::{PowerAction, Services, SysState};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppKind {
    Settings,
    Notes,
    /// The Task Manager.
    Tasks,
    /// The clipboard history.
    Clipboard,
    /// A window owned by an external Wayland client (id assigned by the compositor).
    External(u32),
}
pub struct AppDef {
    pub kind: AppKind,
    pub name: &'static str,
    pub icon: Icon,
    pub size: (f32, f32),
}
pub const APPS: [AppDef; 4] = [
    AppDef { kind: AppKind::Settings, name: "Settings", icon: Icon::Settings, size: (800.0, 600.0) },
    AppDef { kind: AppKind::Notes, name: "Notes", icon: Icon::Notes, size: (480.0, 360.0) },
    AppDef { kind: AppKind::Tasks, name: "Task Manager", icon: Icon::Tasks, size: (860.0, 580.0) },
    AppDef { kind: AppKind::Clipboard, name: "Clipboard", icon: Icon::Clipboard, size: (460.0, 560.0) },
];
/// Launcher button + one dock slot per app.
pub const DOCK_N: usize = APPS.len() + 1;

/// What a dock slot represents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockSlot {
    Launcher,
    App(usize),
    /// An installed application pinned to the dock (index into `installed`).
    Pinned(usize),
    /// A window of an app that has no pinned entry (by window id); minimized ones stay here.
    Window(u32),
}
fn atomic_write(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.glass-tmp", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}
fn byte_at(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map(|(b, _)| b).unwrap_or(s.len())
}
fn def(k: AppKind) -> &'static AppDef {
    APPS.iter().find(|a| a.kind == k).expect("not a built-in app")
}
fn app_icon_of(k: AppKind) -> Icon {
    APPS.iter().find(|a| a.kind == k).map(|a| a.icon).unwrap_or(Icon::Generic)
}

/// Pixels and metadata of an external client's surface (pushed by the compositor).
pub struct ExtSurface {
    pub title: String,
    /// The client's app id (matches a desktop entry's StartupWMClass or id).
    pub app_id: String,
    pub pm: Option<ClientImage>,
    /// `pm` with the glass key colour made transparent (glass-aware apps only), and a flag for whether to use it.
    pub keyed: Option<Pixmap>,
    pub popups: Vec<ExtPopup>,
    /// Buffer pixels per logical unit (the app's wl_surface buffer scale; 1 for apps that ignore our output scale).
    pub bscale: f32,
    /// Entered fullscreen by itself (a screen-sized buffer), not by request.
    pub auto_fs: bool,
    /// Fullscreen was just left: a frame still drawn at the screen's size does not mean it is wanted again.
    pub left_fs: bool,
    /// An X11 (Xwayland) client: the shell reports its screen position to the compositor.
    pub x11: bool,
    pub placed: (i32, i32, u32, u32),
    /// The app draws its own title bar and borders (client-side decorations, e.g. Firefox): the shell adds no frame.
    pub csd: bool,
    /// The process that owns the window (for the Task Manager), when known.
    pub pid: Option<u32>,
    /// Every pixel of the window is solid (nothing behind it shows).
    pub opaque: bool,
    /// Content size last sent to the client as a configure.
    pub configured: (u32, u32),
    /// Whether the client was last told it is (maximized, tiled).
    pub told: (bool, bool),
    /// The window this one is a dialog of (xdg parent, X11 transient-for): it stays above that window.
    pub parent: Option<u32>,
}
/// Things the shell wants the compositor to tell clients.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    Configure { id: u32, w: u32, h: u32 },
    /// A window became (or stopped being) maximized or tiled: apps drop their shadows and rounded corners then.
    States { id: u32, maximized: bool, tiled: bool },
    Close { id: u32 },
    /// Log out: end the session.
    Quit,
    /// Switch the display to this mode (physical pixels, Hz).
    SetMode { w: u32, h: u32, hz: u32 },
    /// Enter or leave fullscreen (w, h: the size the client should use).
    Fullscreen { id: u32, on: bool, w: u32, h: u32 },
    /// Where an X11 window's content sits on screen (and how large it is).
    Place { id: u32, x: i32, y: i32, w: u32, h: u32 },
    /// Start an installed application (argv from its desktop entry).
    Launch { argv: Vec<String> },
    /// Type this text into the focused application (the emoji picker).
    TypeText(String),
    /// Put text on the clipboard.
    SetClipboard(String),
    /// Put a remembered copy back on the clipboard.
    UseClip(u64),
    /// Forget one remembered copy, or all of them.
    ForgetClips(Option<u64>),
    /// Fetch the clipboard text and hand it to `Desktop::paste_text`.
    Paste,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LaunchTarget {
    Builtin(AppKind),
    Installed(Vec<String>),
    /// Typed web address: opens in the default browser.
    Url(String),
    /// Typed arithmetic: shows the answer.
    Calc(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherEntry {
    pub name: String,
    pub icon: Icon,
    pub target: LaunchTarget,
    /// Index into `Desktop::installed` for installed applications.
    pub app: Option<usize>,
}
pub const LAUNCHER_COLS: usize = 5;
pub const LAUNCHER_ROWS: usize = 3;

pub struct Window {
    pub id: u32,
    pub app: AppKind,
    pub rect: Rect,
    pub open: Spring,
    pub closing: bool,
    pub text: String,
    /// Settings page index (Appearance, Notifications, Accessibility).
    pub page: usize,
    /// Notes: file on disk, unsaved-changes flag, caret as a char index.
    pub path: Option<std::path::PathBuf>,
    pub dirty: bool,
    pub caret: usize,
    pub minimized: bool,
    /// Some(previous rect) while maximized.
    pub restore: Option<Rect>,
    /// Some(previous rect) while fullscreen.
    pub fs_restore: Option<Rect>,
}

/// A window's recorded layers, kept while another window (or itself) is moved.
struct WinDrawing {
    /// Everything but the position that its drawing depends on (see `Desktop::drawing_key`).
    key: u64,
    at: std::time::Instant,
    /// Where it was drawn, in screen pixels.
    at_px: (i32, i32),
    layers: Vec<glass_ui::canvas::Layer>,
}
/// How long a kept window drawing may be shown: whatever a window shows by itself (a clock, a page that fills in)
/// still moves on, a few times a second, while another window is carried.
const WIN_DRAWING_FOR: std::time::Duration = std::time::Duration::from_millis(250);

#[derive(Clone, Copy)]
pub(crate) enum DragKind {
    Move { off_x: f32, off_y: f32 },
    /// A maximized/snapped window was pressed: it restores and starts moving once the pointer travels a few pixels.
    UnmaxMove { sx: f32, sy: f32 },
    Resize { start_w: f32, start_h: f32, mx: f32, my: f32 },
}
pub(crate) struct Drag {
    id: u32,
    kind: DragKind,
}

const MIN_W: f32 = 320.0;
const MIN_H: f32 = 200.0;
/// Height of a window's title bar (scales with the density setting).
pub fn title_h() -> f32 {
    glass_ui::tokens::title_base() * glass_ui::tokens::density()
}

/// How long a changed resolution or refresh rate waits to be kept.
pub const KEEP_MS: f32 = 15_000.0;
/// A display change that goes back unless kept.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeConfirm {
    /// The connector, empty when the backend gives none.
    pub screen: String,
    pub old: (u32, u32, u32),
    pub left_ms: f32,
}

pub struct Desktop {
    pub settings: Settings,
    pub tokens: Tokens,
    pub windows: Vec<Window>,
    pub ui: Ui,
    pub w: f32,
    pub h: f32,
    pub launcher_open: bool,
    pub launcher_anim: Spring,
    /// Installed applications (from desktop entries); only offered when a compositor can run them.
    pub installed: Vec<crate::apps::DesktopApp>,
    pub external_launch: bool,
    pub launcher_sel: usize,
    /// Wheel movement not yet worth a whole row (touchpads send small steps), and a scroll bar being dragged.
    launcher_wheel_acc: f32,
    launcher_bar_drag: bool,
    /// Keyboard focus inside the dock (F2): index of the focused slot.
    pub dock_focus: Option<usize>,
    dock_drag: Option<bar_items::DockDrag>,
    desktop_shown: Vec<u32>,
    drag_stretch: Spring,
    pub dock_reveal: Spring,
    pub or_windows: Vec<ExtPopup>,
    /// What we know about the screen (the compositor fills it in) and the UI scale chosen from it.
    pub display: glass_ui::display::DisplayInfo,
    pub scale: f32,
    scale_ready: bool,
    /// Physical canvas size at the last frame.
    pub phys: (u32, u32),
    icon_cache: std::collections::HashMap<String, Option<std::sync::Arc<Pixmap>>>,
    icon_tint_key: (u8, Option<[u8; 3]>),
    pub(crate) icon_roots: Option<Vec<std::path::PathBuf>>,
    icon_budget: u8,
    direct_ok: bool,
    dock_hide_ms: f32,
    pub calendar_open: bool,
    pub cal_month: i32,
    pub switcher: Option<usize>,
    pub osd: Option<Osd>,
    pub history: Vec<HistItem>,
    /// Desktop widgets (clock, calendar, ...) and their edit mode.
    pub widgets: WidgetLayer,
    /// Sticky notes on the desktop.
    pub notes: notes::NotesLayer,
    /// An application is dragging something between windows (a badge follows the pointer).
    pub dragging_files: bool,
    /// The layout and zone each split window is in (for refitting when screens or gaps change).
    snapped: std::collections::HashMap<u32, (usize, usize)>,
    /// The gaps windows were last fitted with.
    fitted_gaps: (f32, f32, f32),
    /// Which pages each of the desktop's windows has shown (the mouse's back and forward buttons).
    page_history: std::collections::HashMap<u32, nav::PageHistory>,
    pub emoji: Option<emoji_picker::EmojiPicker>,
    pub spotlight: spotlight::Spotlight,
    /// Settings pages are being drawn only to learn their labels: they must start nothing.
    pub indexing: bool,
    /// Settings is waiting for a new key combination: (action, add to its keys).
    pub recording: Option<(String, bool)>,
    /// Dimming, screen off, sleep and the lid.
    pub power: power::Power,
    /// Setting up a shortcut, or choosing an application's icon.
    pub shortcut_dialog: Option<shortcuts::ShortcutDialog>,
    /// Music players (real sessions start it when first needed), what they play, and the sound for visualizers.
    pub media: Option<media::Media>,
    pub media_enabled: bool,
    pub updates: updates_ui::UpdatesState,
    pub printers: printers_ui::PrintersState,
    /// What the last frame sounded like, whether to greet with the startup sound, and the sample Settings plays next.
    heard: Option<sounds_ui::Heard>,
    pub greet: bool,
    sample: usize,
    pub player: Option<media::Player>,
    pub audio: Option<media::Audio>,
    pub levels: media::Levels,
    /// (a visible widget shows the player, a visible widget shows the sound)
    media_wanted: (bool, bool),
    /// When the sound was last wanted, and when capturing may be tried again after it failed.
    audio_used: std::time::Instant,
    audio_retry: std::time::Instant,
    media_redrawn: std::time::Instant,
    /// Settings → Graphics: what was found (looked up when the page is first shown).
    pub graphics: Option<crate::graphics::Report>,
    /// More than one graphics card (asked once, when a menu first needs to know).
    two_cards: Option<bool>,
    /// The notification service (set by real sessions): other apps' notifications arrive through it.
    pub notifyd: Option<crate::notifyd::Daemon>,
    /// Other programs' tray icons (real sessions).
    pub tray: Option<crate::tray::Tray>,
    pub tray_ui: tray_ui::TrayUi,
    /// BlueZ (real sessions) and what its parts of the interface show.
    pub bt: Option<crate::bluez::Bluetooth>,
    pub bt_ui: bt_ui::BtUi,
    /// The wallpaper library, the decoded picture behind the current one, thumbnails, the animated player and the two dialogs.
    pub library: Vec<glass_ui::library::Entry>,
    library_ready: bool,
    wp_src: Option<(String, std::sync::Arc<Pixmap>)>,
    pub wp_thumbs2: std::collections::HashMap<String, Option<std::sync::Arc<Pixmap>>>,
    anim: Option<wallpaper_ui::Anim>,
    wallpaper_dirty: bool,
    wallpaper_version: u64,
    pub crop_ui: Option<CropEditor>,
    /// The screen frozen for choosing what to keep (Super+Shift+S), and the picture a finished choice left.
    pub snip: Option<snip_ui::Snip>,
    shot_done: Option<Pixmap>,
    pub add_ui: Option<AddPicker>,
    pub wp_group: usize,
    /// Screen sharing: the portal backend (set by real sessions), the question being asked, the ones waiting, who is watching.
    pub screencast: Option<crate::screencast::Portal>,
    pub share_ask: Option<(u64, String)>,
    share_queue: Vec<(u64, String)>,
    pub share_apps: Vec<String>,
    share_last: std::time::Instant,
    pub font_ui: Option<fonts_ui::FontPicker>,
    pub font_job: Option<fonts_ui::Job>,
    pub font_msg: Option<String>,
    /// Network details beyond Wi-Fi (Settings), off until a real session switches it on.
    pub net: net_ui::Net,
    pub cursor_ui: cursor_ui::CursorUi,
    /// A theme's font waiting for another download to finish.
    pub wanted_font: Option<String>,
    /// Google's font list being fetched.
    pub font_list_job: Option<fonts_ui::ListJob>,
    /// Families whose names the picker has already drawn in their own letters.
    pub font_previews: std::collections::HashSet<String>,
    pub fonts_cache: Option<Vec<glass_ui::fonts::Family>>,
    pub wp_remove_armed: Option<String>,
    polkit_rects_extra: Vec<(String, Rect)>,
    /// The polkit agent (set by real sessions) and the dialog it is showing, with the requests waiting behind it.
    pub polkit: Option<crate::polkit::Agent>,
    pub polkit_dialog: Option<PolkitDialog>,
    pub polkit_queue: Vec<crate::polkit::Request>,
    polkit_rects: Vec<(String, Rect)>,
    /// Windows of the other virtual desktops (index = desktop; the current desktop's entry is empty).
    pub parked: Vec<Vec<Window>>,
    pub cur_desk: usize,
    pub overview: bool,
    /// The screen is locked: only the lock screen is drawn and nothing else gets input.
    pub locked: bool,
    /// A kiosk session (the login screen): no taskbar, menus or shortcuts; keys and pointer go to the one fullscreen app.
    pub kiosk: bool,
    /// Accounts / login information for Settings, loaded when the page opens.
    pub sec_info: Option<crate::desktop::accounts_ui::SecInfo>,
    pub lock: LockState,
    /// Milliseconds since the last input, for the idle lock; and whether a client asked for the screen to stay on.
    pub idle_ms: f32,
    idle_tick: std::time::Instant,
    heartbeat: std::time::Instant,
    idle_ptr: (f32, f32),
    pub idle_inhibit: bool,
    pub desk_osd: Option<DeskOsd>,
    pub tip: (Option<usize>, f32),
    low_batt_warned: bool,
    pub snap_preview: Option<(usize, usize)>,
    pub snap_preview_max: bool,
    pub ctx: Option<CtxMenu>,
    helpers_key: (String, usize),
    ctx_anim: Spring,
    rclicked: bool,
    pub snap_win: Option<u32>,
    snap_hover: (u32, f32),
    snap_anim: Spring,
    drag_prev: (f32, f32),
    pub drag_fx: Option<drag_fx::DragFx>,
    /// While a window is moved: what each window drew last, to be put down again (moved) while nothing in it changed.
    win_cache: std::collections::HashMap<u32, WinDrawing>,
    /// Window drawings put down again instead of drawn (counted for tests and measurements).
    pub windows_reused: u64,
    /// Remembered copies, newest first (the compositor fills it), and the one the keyboard is on.
    pub clips: Vec<clip_ui::ClipItem>,
    pub clip_selected: usize,
    pub qs_anim: Spring,
    last_insets: (f32, f32, f32, f32),
    srects: Vec<(String, Rect)>,
    sp: settings_ui::Pane,
    set_scroll: f32,
    side_scroll: f32,
    /// The open drop-down list (keyed by its row's label), the choice waiting for that row, and wheel movement for it.
    pub dropdown: Option<(String, glass_ui::dropdown::Dropdown)>,
    dropdown_pick: Option<(String, usize)>,
    dropdown_wheel: f32,
    dropdown_seen: bool,
    /// Taskbar window previews.
    pub peek: peek::Peek,
    /// The file associations, read when the Default Apps page opens.
    pub assoc: Option<glass_ui::mime::Associations>,
    /// The Task Manager.
    pub tasks: TaskState,
    anim_demo: Spring,
    anim_demo_at: f32,
    set_content_h: f32,
    set_page_prev: usize,
    ui_row_clicked: bool,
    pub renderer_info: String,
    /// How long the parts of a frame take (lines, from the display backend), for About and the readout.
    pub frame_report: Vec<String>,
    /// How much the glass does, when the desktop chose (shown in About).
    pub glass_note: String,
    /// Seconds into a screen recording, while one is going on (the display session sets it).
    pub recording_secs: Option<u64>,
    reset_armed: bool,
    pub services: Option<Services>,
    pub sys: SysState,
    pub qs_open: bool,
    /// Quick Settings is showing the sound devices.
    pub qs_audio: bool,
    /// The power menu of the status area, and where the keyboard or a first click is in it.
    pub power_open: bool,
    pub(crate) power_button: power_ui::PowerState,
    qs_button: Rect,
    net_sel: Option<String>,
    net_password: String,
    net_input: bool,
    power_pending: Option<(PowerAction, f32)>,
    power_armed: Option<PowerAction>,
    power_menu: bool,
    pending_volume: Option<(u8, f32)>,
    last_vol_sent: f32,
    pub clock_text: String,
    /// Page a newly opened Settings window starts on.
    pub default_settings_page: usize,
    /// The corner the pointer is in, for how long (ms), and whether its action has run.
    corner_dwell: Option<(usize, f32, bool)>,
    /// The pointer has been somewhere (before that its position is only where it starts).
    pointer_seen: bool,
    /// This computer's name and the signed-in user, for Settings > Home (read once).
    home_names: Option<(String, String)>,
    pub launcher_row0: usize,
    pub query: String,
    pub dock_hover: Vec<Spring>,
    last_title_click: (u32, f32),
    pub externals: std::collections::HashMap<u32, ExtSurface>,
    /// Dialogs already placed over their owner (once each; the person may move them afterwards).
    centred_dialogs: std::collections::HashSet<u32>,
    /// The connected screens as the backend reports them, and where they are (empty with a single screen).
    monitors: Vec<glass_ui::display::DisplayInfo>,
    screens: Vec<glass_ui::display::Screen>,
    /// Settings > Displays: the screen being edited, and one being dragged (name, grab offset).
    monitor_selected: String,
    monitor_drag: Option<(String, f32, f32)>,
    pub mode_confirm: Option<ModeConfirm>,
    drives: drives_ui::DrivesState,
    /// Whether the screens took the night light's colours (None: not tried).
    pub night_taken: Option<bool>,
    pub events: Vec<ShellEvent>,
    pub clock_ms: f32,
    last_top: Option<u32>,
    next_id: u32,
    drag: Option<Drag>,
    settings_dirty: bool,
    wallpaper: Option<Pixmap>,
    wallpaper_key: (u32, u32, bool, usize, usize, u64, (bool, u32, u32)),
    /// Small previews of the wallpaper pictures for Settings (made a few per frame).
    pub wp_thumbs: Vec<Option<std::sync::Arc<Pixmap>>>,
    /// Settings search: the text, whether the box has the keyboard, the index of every setting, the chosen result, a pending
    /// jump to a setting and the highlight that follows it.
    pub set_query: String,
    pub set_search_focus: bool,
    /// Keyboard page: the layout picker, its filter text and the box for trying the layout out.
    /// Bluetooth page: the device whose details are open, a pending 'forget', game controllers and the live tester.
    pub bt_open: Option<String>,
    pub bt_forget_armed: Option<String>,
    pub controllers: Vec<crate::controllers::Controller>,
    pub controllers_at: f32,
    pub tester: Option<crate::controllers::Tester>,
    pub kb_test: String,
    pub kb_test_focus: bool,
    pub search_index: Option<Vec<settings_ui::SearchEntry>>,
    pub search_sel: usize,
    pub search_goto: Option<(String, usize, bool)>,
    pub search_flash: (String, f32),
    pub settings_busy: bool,
    /// The cursors of the text boxes, by name.
    carets: std::collections::HashMap<String, glass_ui::caret::Caret>,
    /// The modifiers held with the editing keys.
    key_mods: glass_ui::edit::Mods,
    /// The file picker; a session gives the desktop one.
    pub browse: Option<glass_ui::picker::Browse<boxes::Asked>>,
    pub saves: u32,
    pub toasts: Vec<Toast>,
}

pub struct Toast {
    pub title: String,
    pub body: String,
    /// The app that sent it (empty for the shell's own).
    pub app: String,
    /// The id an app was given for it, so it can be replaced or closed.
    pub ext_id: Option<u32>,
    /// How long it stays, in ms (f32::MAX until dismissed).
    pub ttl: f32,
    pub age: f32,
    pub pos: Spring,
    /// Where it leads when clicked.
    pub target: notify_ui::Target,
    /// Sliding out, for this many ms so far.
    pub leaving: Option<f32>,
    /// How far down the stack it is drawn (it glides there).
    pub lift: Option<f32>,
}
pub const TOAST_MS: f32 = 5000.0;
pub const TOAST_W: f32 = 320.0;
pub const TOAST_H: f32 = 72.0;
pub const MAX_TOASTS: usize = 4;
/// External content is inset from the glass frame (rounded corners).
static EXT_PAD_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x40c00000); // 6.0
/// Space between the glass frame and a hosted app's content (a setting; refreshed every frame).
pub fn ext_pad() -> f32 {
    f32::from_bits(EXT_PAD_BITS.load(std::sync::atomic::Ordering::Relaxed))
}
/// The sentinel colour glass-aware apps (Files, ...) paint their background with: the shell shows the glass through it.
pub const GLASS_KEY: [u8; 3] = glass_ui::tokens::GLASS_KEY;
/// Content size for a client, given the window rect.
pub fn ext_size(r: Rect) -> (u32, u32) {
    ext_size_c(r, false)
}
/// Like `ext_size`; an app with client-side decorations gets the whole window rect.
pub fn ext_size_c(r: Rect, csd: bool) -> (u32, u32) {
    if csd {
        (r.w.max(1.0) as u32, r.h.max(1.0) as u32)
    } else {
        ((r.w - 2.0 * ext_pad()).max(1.0) as u32, (r.h - title_h() - ext_pad()).max(1.0) as u32)
    }
}
/// (side/bottom padding, title bar height) the shell adds around this window's content.
pub fn deco(csd: bool) -> (f32, f32) {
    if csd { (0.0, 0.0) } else { (ext_pad(), title_h()) }
}
/// Sidebar display order (page indices): essentials first.

/// Glass page rows: 0 style presets, 1 refraction, 2 chromatic aberration, 3 opacity, 4 bezel width.
/// Style presets: refraction, chromatic aberration, blur, bezel width, glass opacity.

pub fn content_rect(win: Rect) -> Rect {
    Rect::new(win.x, win.y + title_h(), win.w, win.h - title_h())
}
static BUTTONS_LEFT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Window buttons on the left (macOS-style) instead of the right (Windows-style); a setting, refreshed every frame.
pub fn buttons_left() -> bool {
    BUTTONS_LEFT.load(std::sync::atomic::Ordering::Relaxed)
}
static BUTTON_SIZE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The window buttons' size (a setting; never taller than the title bar allows).
pub fn button_size() -> f32 {
    let v = f32::from_bits(BUTTON_SIZE_BITS.load(std::sync::atomic::Ordering::Relaxed));
    (if v > 0.0 { v } else { 24.0 }).min(title_h() - 2.0)
}
/// The rect of the button `slot` places from the window's edge (left: close, minimize, maximize; right: close, maximize, minimize).
fn button_rect(win: Rect, slot: usize) -> Rect {
    let s = button_size();
    let step = s + s / 6.0;
    let x = if buttons_left() { win.x + 12.0 + slot as f32 * step } else { win.right() - 10.0 - s - slot as f32 * (step + 2.0) };
    Rect::new(x, win.y + (title_h() - s) / 2.0, s, s)
}
pub fn close_rect(win: Rect) -> Rect {
    button_rect(win, 0)
}
pub fn maximize_rect(win: Rect) -> Rect {
    button_rect(win, if buttons_left() { 2 } else { 1 })
}
pub fn minimize_rect(win: Rect) -> Rect {
    button_rect(win, if buttons_left() { 1 } else { 2 })
}
/// x where the title area starts and ends (between the app icon and the buttons).
pub fn title_span(win: Rect) -> (f32, f32) {
    if buttons_left() { (maximize_rect(win).right() + 40.0, win.right() - 14.0) } else { (win.x + 46.0, minimize_rect(win).x - 12.0) }
}
pub fn grip_rect(win: Rect) -> Rect {
    Rect::new(win.right() - 22.0, win.bottom() - 22.0, 22.0, 22.0)
}

impl Desktop {
    pub fn new(w: u32, h: u32, settings: Settings) -> Desktop {
        let tokens = Tokens::from_settings(&settings);
        Desktop {
            settings,
            tokens,
            windows: vec![],
            ui: Ui::default(),
            w: w as f32,
            h: h as f32,
            launcher_open: false,
            launcher_anim: Spring::new(0.0, SPRING_SMOOTH),
            installed: vec![],
            external_launch: false,
            launcher_sel: 0,
            launcher_wheel_acc: 0.0,
            launcher_bar_drag: false,
            dock_focus: None,
            dock_drag: None,
            desktop_shown: vec![],
            drag_stretch: Spring::new(1.0, SPRING_HOVER),
            dock_reveal: Spring::new(1.0, SPRING_SMOOTH),
            or_windows: vec![],
            display: Default::default(),
            scale: 1.0,
            scale_ready: false,
            phys: (w, h),
            icon_cache: Default::default(),
            icon_tint_key: (0, None),
            icon_roots: None,
            icon_budget: 8,
            direct_ok: false,
            dock_hide_ms: 0.0,
            calendar_open: false,
            cal_month: 0,
            switcher: None,
            osd: None,
            history: vec![],
            widgets: WidgetLayer::new(),
            notes: Default::default(),
            graphics: None,
            emoji: None,
            spotlight: Default::default(),
            indexing: false,
            recording: None,
            power: Default::default(),
            shortcut_dialog: None,
            media: None,
            media_enabled: false,
            updates: Default::default(),
            printers: Default::default(),
            heard: None,
            greet: false,
            sample: 0,
            player: None,
            audio: None,
            levels: Default::default(),
            media_wanted: (false, false),
            audio_used: std::time::Instant::now(),
            audio_retry: std::time::Instant::now(),
            media_redrawn: std::time::Instant::now(),
            page_history: Default::default(),
            snapped: Default::default(),
            fitted_gaps: (6.0, 6.0, 8.0),
            dragging_files: false,
            two_cards: None,
            notifyd: None,
            tray: None,
            tray_ui: Default::default(),
            bt: None,
            bt_ui: Default::default(),
            library: vec![],
            library_ready: false,
            wp_src: None,
            wp_thumbs2: Default::default(),
            anim: None,
            wallpaper_dirty: false,
            wallpaper_version: 0,
            crop_ui: None,
            snip: None,
            shot_done: None,
            add_ui: None,
            wp_group: 0,
            screencast: None,
            share_ask: None,
            share_queue: vec![],
            share_apps: vec![],
            share_last: std::time::Instant::now(),
            font_ui: None,
            font_job: None,
            font_msg: None,
            net: Default::default(),
            cursor_ui: Default::default(),
            fonts_cache: None,
            wanted_font: None,
            font_list_job: None,
            font_previews: Default::default(),
            wp_remove_armed: None,
            polkit_rects_extra: vec![],
            polkit: None,
            polkit_dialog: None,
            polkit_queue: vec![],
            polkit_rects: vec![],
            parked: vec![],
            cur_desk: 0,
            overview: false,
            locked: false,
            kiosk: false,
            sec_info: None,
            lock: LockState::new(),
            idle_ms: 0.0,
            idle_tick: std::time::Instant::now(),
            heartbeat: std::time::Instant::now(),
            idle_ptr: (0.0, 0.0),
            idle_inhibit: false,
            desk_osd: None,
            tip: (None, 0.0),
            low_batt_warned: false,
            snap_preview: None,
            snap_preview_max: false,
            ctx: None,
            helpers_key: (String::new(), usize::MAX),
            ctx_anim: Spring::new(0.0, SPRING_POP),
            rclicked: false,
            snap_win: None,
            snap_hover: (0, 0.0),
            snap_anim: Spring::new(0.0, SPRING_POP),
            drag_prev: (0.0, 0.0),
            drag_fx: None,
            win_cache: Default::default(),
            windows_reused: 0,
            clips: vec![],
            clip_selected: 0,
            qs_anim: Spring::new(0.0, SPRING_SMOOTH),
            last_insets: (0.0, 0.0, 0.0, 0.0),
            srects: vec![],
            sp: Default::default(),
            set_scroll: 0.0,
            side_scroll: 0.0,
            dropdown: None,
            dropdown_pick: None,
            dropdown_wheel: 0.0,
            dropdown_seen: false,
            peek: Default::default(),
            assoc: None,
            tasks: Default::default(),
            anim_demo: Spring::new(0.0, SPRING_POP),
            anim_demo_at: 0.0,
            set_content_h: 0.0,
            set_page_prev: usize::MAX,
            ui_row_clicked: false,
            renderer_info: String::new(),
            frame_report: vec![],
            glass_note: String::new(),
            recording_secs: None,
            reset_armed: false,
            services: None,
            sys: SysState::default(),
            qs_open: false,
            qs_audio: false,
            power_open: false,
            power_button: Default::default(),
            qs_button: Rect::new(0.0, 0.0, 0.0, 0.0),
            net_sel: None,
            net_password: String::new(),
            net_input: false,
            power_pending: None,
            power_armed: None,
            power_menu: false,
            pending_volume: None,
            last_vol_sent: -1e9,
            clock_text: clock_text(),
            default_settings_page: P_HOME,
            corner_dwell: None,
            pointer_seen: false,
            home_names: None,
            launcher_row0: 0,
            query: String::new(),
            dock_hover: vec![Spring::new(0.0, SPRING_HOVER); DOCK_N],
            last_title_click: (0, -1e9),
            clock_ms: 0.0,
            externals: Default::default(),
            centred_dialogs: Default::default(),
            monitors: vec![],
            screens: vec![],
            monitor_selected: String::new(),
            monitor_drag: None,
            mode_confirm: None,
            drives: Default::default(),
            night_taken: None,
            events: vec![],
            last_top: None,
            next_id: 1,
            drag: None,
            settings_dirty: false,
            wallpaper: None,
            wallpaper_key: (0, 0, false, 0, 0, 0, (false, 0, 0)),
            wp_thumbs: vec![],
            set_query: String::new(),
            set_search_focus: false,
            bt_open: None,
            bt_forget_armed: None,
            controllers: vec![],
            controllers_at: -1e9,
            tester: None,
            kb_test: String::new(),
            kb_test_focus: false,
            search_index: None,
            search_sel: 0,
            search_goto: None,
            search_flash: (String::new(), 0.0),
            settings_busy: false,
            carets: Default::default(),
            key_mods: Default::default(),
            browse: None,
            saves: 0,
            toasts: vec![],
        }
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        self.w = w as f32;
        self.h = h as f32;
        self.wallpaper = None;
        self.refit_windows();
    }
    /// Shrink and move a window rect so it lies fully on screen (below the top bar).
    pub fn fit_rect(&self, mut r: Rect) -> Rect {
        // keep windows clear of the taskbar, on the screen they are (mostly) on
        let b = self.work_bounds_in(self.screen_of(r));
        r.w = r.w.min((b.w - 16.0).max(1.0));
        r.h = r.h.min((b.h - 16.0).max(1.0));
        r.x = r.x.clamp(b.x + 8.0, (b.right() - r.w - 8.0).max(b.x + 8.0));
        r.y = r.y.clamp(b.y + 8.0, (b.bottom() - r.h - 8.0).max(b.y + 8.0));
        r
    }
    /// Keep every window on screen after the display size changed; external clients are re-configured.
    fn refit_windows(&mut self) {
        for i in 0..self.windows.len() {
            let screen = self.screen_of(self.windows[i].rect);
            let fitted = if self.windows[i].fs_restore.is_some() {
                screen
            } else if self.windows[i].restore.is_some() {
                match self.snapped.get(&self.windows[i].id) {
                    Some(&(layout, zone)) => self.snap_target_in(layout, zone, screen),
                    None => self.work_area_in(screen),
                }
            } else {
                self.fit_rect(self.windows[i].rect)
            };
            if fitted != self.windows[i].rect {
                self.windows[i].rect = fitted;
                if let AppKind::External(id) = self.windows[i].app {
                    // a fullscreen window has no frame: it gets the screen's size
                    let size = if self.windows[i].fs_restore.is_some() { (fitted.w as u32, fitted.h as u32) } else { ext_size_c(fitted, self.externals.get(&id).is_some_and(|e| e.csd)) };
                    if let Some(ext) = self.externals.get_mut(&id) {
                        if ext.configured != size {
                            ext.configured = size;
                            self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                        }
                    }
                }
            }
        }
    }

    // ---- input ----
    pub fn pointer_move(&mut self, x: f32, y: f32) {
        self.ui.mx = x;
        self.ui.my = y;
        self.pointer_seen = true;
    }
    pub fn pointer_button(&mut self, down: bool) {
        if down && !self.ui.down {
            self.ui.clicked = true;
        }
        if !down && self.ui.down {
            self.ui.released = true;
        }
        self.ui.down = down;
    }
    pub fn key_text(&mut self, s: &str) {
        if self.locked {
            return self.lock_key_text(s);
        }
        if self.polkit_dialog.is_some() {
            return self.polkit_key_text(s);
        }
        if !self.bt_ui.prompts.is_empty() {
            return self.bt_key_text(s);
        }
        if self.add_ui.is_some() {
            return self.add_key_text(s);
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key_text(s);
        }
        if self.emoji.is_some() {
            return self.emoji_text(s);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_text(s);
        }
        if self.share_ask.is_some() {
            return;
        }
        if self.font_ui.is_some() {
            return self.font_key_text(s);
        }
        if s == " " && self.ui.focus.is_some() {
            self.ui.activate = true;
        } else {
            self.ui.typed.push_str(s);
            self.ui.edits.push(glass_ui::ui::TextEdit::Type(s.to_string()));
        }
    }
    pub fn key_backspace(&mut self) {
        if self.locked {
            return self.lock_key_backspace();
        }
        if self.polkit_dialog.is_some() {
            return self.polkit_key_backspace();
        }
        if !self.bt_ui.prompts.is_empty() {
            return self.bt_key_backspace();
        }
        if self.add_ui.is_some() {
            return self.add_key_backspace();
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::Backspace);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Backspace);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Backspace);
        }
        if self.font_ui.is_some() {
            return self.font_key_backspace();
        }
        self.ui.backspace = true;
        let m = self.key_mods;
        self.ui.edits.push(glass_ui::ui::TextEdit::Key(glass_ui::edit::Key::Backspace, m));
    }
    pub fn key_tab(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::Tab);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Tab);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Tab);
        }
        self.ui.tab = true;
    }
    pub fn key_enter(&mut self) {
        if self.locked {
            return self.lock_submit();
        }
        if self.power_open && !self.input_captured() {
            return self.power_enter();
        }
        if self.clipboard_on_top() {
            return self.clip_choose(self.clip_selected);
        }
        if self.polkit_dialog.is_some() {
            return self.polkit_submit();
        }
        if !self.bt_ui.prompts.is_empty() {
            return self.bt_key_enter();
        }
        if !self.drives.prompts.is_empty() && self.ui.focus.is_none() {
            return self.answer_drive(drives_ui::OPEN);
        }
        if self.add_ui.is_some() {
            return self.add_submit_path();
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::Enter);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Enter);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Enter);
        }
        if self.share_ask.is_some() || self.font_ui.is_some() {
            return;
        }
        if self.crop_ui.is_some() {
            return self.crop_apply();
        }
        if self.snip.is_some() {
            return self.snip_enter();
        }
        self.ui.activate = true;
        self.ui.typed.push('\n');
        self.ui.edits.push(glass_ui::ui::TextEdit::Type("\n".into()));
    }
    /// F4: Quick Settings (Wi-Fi, sound, Bluetooth, power).
    pub fn key_quick_settings(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        self.toggle_quick_settings();
        self.ui.focus = None;
    }
    pub fn key_escape(&mut self) {
        if self.locked {
            return self.lock_key_escape();
        }
        if self.polkit_dialog.is_some() {
            return self.polkit_cancel();
        }
        if !self.bt_ui.prompts.is_empty() {
            return self.bt_answer(crate::bluez::Answer::No);
        }
        if !self.drives.prompts.is_empty() {
            return self.answer_drive(drives_ui::NOTHING);
        }
        if self.add_ui.is_some() {
            self.add_ui = None;
            return;
        }
        if self.shortcut_dialog.is_some() {
            return self.close_shortcut_dialog();
        }
        if self.emoji.take().is_some() {
            return;
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Escape);
        }
        if self.dropdown.take().is_some() {
            return;
        }
        if self.share_ask.is_some() {
            return self.share_answer(false);
        }
        if self.font_ui.is_some() {
            self.font_ui = None;
            return;
        }
        if self.crop_ui.is_some() {
            return self.crop_cancel();
        }
        if self.snip.is_some() {
            return self.snip_cancel();
        }
        if self.set_search_focus || !self.set_query.is_empty() {
            self.set_query.clear();
            self.set_search_focus = false;
        } else if self.close_tray_popups() {
        } else if std::mem::take(&mut self.bt_ui.popup) {
        } else if self.ctx.is_some() {
            self.ctx = None;
        } else if self.overview {
            self.overview = false;
        } else if self.widgets.edit {
            self.toggle_widget_edit();
        } else if self.switcher.is_some() {
            self.switcher = None;
        } else if self.power_open {
            self.power_open = false;
        } else if self.calendar_open {
            self.calendar_open = false;
        } else if self.qs_open && self.qs_audio {
            self.qs_audio = false;
        } else if self.qs_open {
            self.qs_open = false;
            self.power_menu = false;
        } else if self.dock_focus.is_some() {
            self.dock_focus = None;
        } else if self.launcher_open {
            self.launcher_open = false;
        } else {
            self.ui.focus = None;
        }
    }
    /// Show a toast unless Do-not-disturb is on. Returns whether it was shown.
    pub fn notify(&mut self, title: &str, body: &str) -> bool {
        self.push_notification(title, body, "", None, TOAST_MS, false)
    }
    /// The one place a notification enters: the history, and a pop-up unless Do not disturb hides it (critical ones still show).
    pub(super) fn push_notification(&mut self, title: &str, body: &str, app: &str, ext_id: Option<u32>, ttl: f32, critical: bool) -> bool {
        // a notification an app asked to replace: the old pop-up and history entry go away first
        if let Some(id) = ext_id {
            self.toasts.retain(|t| t.ext_id != Some(id));
            self.history.retain(|h| h.ext_id != Some(id));
        }
        // the notification centre keeps everything, even while Do not disturb hides the pop-ups
        self.history.push(HistItem { title: title.into(), body: body.into(), app: app.into(), ext_id, at: chrono::Local::now(), target: Default::default() });
        if self.history.len() > extras::HISTORY_MAX {
            self.history.remove(0);
        }
        if self.settings.dnd && !critical {
            return false;
        }
        self.toasts.push(Toast { title: title.into(), body: body.into(), app: app.into(), ext_id, ttl, age: 0.0, pos: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) }, target: Default::default(), leaving: None, lift: None });
        while self.toasts.len() > MAX_TOASTS {
            let old = self.toasts.remove(0);
            self.tell_closed(old.ext_id, 1);
        }
        true
    }
    /// Say where the newest notification leads.
    pub fn set_notification_target(&mut self, target: notify_ui::Target) {
        let id = self.history.last().map(|h| (h.ext_id, h.title.clone()));
        if let Some(h) = self.history.last_mut() {
            h.target = target.clone();
        }
        if let Some(t) = self.toasts.last_mut().filter(|t| id.as_ref().is_some_and(|i| i.0 == t.ext_id && i.1 == t.title)) {
            t.target = target;
        }
    }
    /// Tell the app that sent a notification that it is gone.
    pub(super) fn tell_closed(&self, id: Option<u32>, reason: u32) {
        if let (Some(id), Some(d)) = (id, &self.notifyd) {
            d.closed(id, reason);
        }
    }
    /// Notifications from other apps (the D-Bus service): pop-ups and history entries; requests to close one.
    pub(super) fn poll_notifyd(&mut self) -> bool {
        let mut changed = false;
        let (mut incoming, mut closes) = (vec![], vec![]);
        if let Some(d) = &self.notifyd {
            incoming.extend(d.rx.try_iter());
            closes.extend(d.close_rx.try_iter());
        }
        for n in incoming {
            changed = true;
            let title = if n.summary.is_empty() { n.app.clone() } else { n.summary.clone() };
            let ttl = match n.timeout_ms {
                0 => f32::MAX,
                t if t > 0 => t as f32,
                _ if n.urgency == 0 => 3500.0,
                _ if n.urgency == 2 => 12_000.0,
                _ => TOAST_MS,
            };
            self.push_notification(&title, &n.body, &n.app, Some(n.id), ttl, n.urgency == 2);
            self.set_notification_target(notify_ui::Target { action: n.default_action, link: n.link, desktop: n.desktop, resident: n.resident });
        }
        for id in closes {
            changed = true;
            match self.toasts.iter().position(|t| t.ext_id == Some(id) && t.leaving.is_none()) {
                Some(k) => self.dismiss_toast(k, 3),
                None => self.tell_closed(Some(id), 3),
            }
        }
        changed
    }
    pub fn key_up(&mut self) {
        if self.power_open && !self.input_captured() {
            return self.power_move(-1);
        }
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Up);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Up);
        }
        if self.clipboard_on_top() {
            return self.clip_move(-1);
        }
        self.ui.nav_up = true;
    }
    pub fn key_down(&mut self) {
        if self.power_open && !self.input_captured() {
            return self.power_move(1);
        }
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Down);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Down);
        }
        if self.clipboard_on_top() {
            return self.clip_move(1);
        }
        self.ui.nav_down = true;
    }
    pub fn key_left(&mut self) {
        if self.edit_key(glass_ui::edit::Key::Left) {
            return;
        }
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::Left);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Left);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Left);
        }
        self.ui.nav_left = true;
    }
    pub fn key_right(&mut self) {
        if self.edit_key(glass_ui::edit::Key::Right) {
            return;
        }
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::Right);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Right);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Right);
        }
        self.ui.nav_right = true;
    }
    pub fn key_home(&mut self) {
        if self.edit_key(glass_ui::edit::Key::Home) {
            return;
        }
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::Home);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::Home);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::Home);
        }
        self.ui.nav_home = true;
    }
    pub fn key_end(&mut self) {
        if self.edit_key(glass_ui::edit::Key::End) {
            return;
        }
        if self.input_captured() || self.kiosk {
            return;
        }
        if self.shortcut_dialog.is_some() {
            return self.shortcut_key(glass_ui::edit::Key::End);
        }
        if self.emoji.is_some() {
            return self.emoji_key(glass_ui::edit::Key::End);
        }
        if self.spotlight.open.is_some() {
            return self.spotlight_key(glass_ui::edit::Key::End);
        }
        self.ui.nav_end = true;
    }
    /// Area a maximized window occupies: clear of the taskbar.
    pub fn work_area(&self) -> Rect {
        self.work_area_in(self.primary())
    }
    /// Where a maximized window goes on `screen`: inside the gaps chosen for the screen's edges and the taskbar.
    pub fn work_area_in(&self, screen: Rect) -> Rect {
        let b = self.work_bounds_in(screen);
        let (edge, bar) = (self.settings.win_gap_edge, self.settings.win_gap_bar);
        // a side the taskbar takes room from gets the taskbar's gap
        let gap = |taken: f32| if taken > 0.5 { bar } else { edge };
        let (l, t) = (gap(b.x - screen.x), gap(b.y - screen.y));
        let (r, bt) = (gap(screen.right() - b.right()), gap(screen.bottom() - b.bottom()));
        Rect::new(b.x + l, b.y + t, (b.w - l - r).max(MIN_W), (b.h - t - bt).max(MIN_H))
    }
    fn toast_under(&self, x: f32, y: f32) -> bool {
        (0..self.toasts.len()).any(|k| self.toast_rect(k).contains(x, y))
    }
    pub fn toast_rect(&self, k: usize) -> Rect {
        let b = self.work_bounds();
        let down = self.toasts.get(k).and_then(|t| t.lift).unwrap_or(k as f32 * (TOAST_H + 10.0));
        Rect::new(b.right() - 16.0 - TOAST_W, b.y + 14.0 + down, TOAST_W, TOAST_H)
    }
    /// Indices into `installed` of the pinned apps that are installed, in pin order.
    pub fn pinned_indices(&self) -> Vec<usize> {
        self.settings.dock_pins.iter().filter_map(|id| self.installed.iter().position(|a| &a.id == id)).collect()
    }
    fn app_matches(&self, installed_idx: usize, ext_id: u32) -> bool {
        let (Some(app), Some(ext)) = (self.installed.get(installed_idx), self.externals.get(&ext_id)) else { return false };
        let stem = app.id.trim_end_matches(".desktop");
        !ext.app_id.is_empty() && (ext.app_id == app.wm_class || ext.app_id == stem || ext.app_id.eq_ignore_ascii_case(&app.name))
    }
    fn windows_of(&self, installed_idx: usize) -> Vec<usize> {
        (0..self.windows.len()).filter(|&i| matches!(self.windows[i].app, AppKind::External(id) if !self.windows[i].closing && self.app_matches(installed_idx, id))).collect()
    }
    /// Open a web link in the default browser chosen in Settings. Returns false (with a notification) when it cannot.
    pub fn open_url(&mut self, url: &str) -> bool {
        match crate::links::open_argv(&self.settings, &self.installed, url) {
            Some(argv) => {
                self.events.push(ShellEvent::Launch { argv });
                true
            }
            None => {
                if crate::links::is_web_url(url) {
                    self.notify("No web browser found", "Install a browser, then pick it in Settings > General.");
                }
                false
            }
        }
    }
    /// Test/tooling helper: add a hosted-app window with the given app id without a compositor.
    pub fn open_external_for_test(&mut self, app_id: &str, title: &str) -> u32 {
        let id = 9000 + self.next_id;
        self.add_external(id, title);
        self.set_external_app_id(id, app_id);
        id
    }
    /// The themed icon of an installed application (loaded lazily, a few per frame; None until it is ready or if absent).
    /// The icon of an open window, the same everywhere (title bar, taskbar, switcher, overview).
    pub(super) fn draw_window_icon(&mut self, c: &mut Canvas, r: Rect, i: usize) {
        if matches!(self.windows[i].app, AppKind::External(id) if self.externals.get(&id).is_some_and(|e| e.app_id == "glass-installer")) {
            return glass_ui::brand::mark(c, r);
        }
        match self.installed_idx_of_window(i).and_then(|k| self.installed_icon(k)) {
            Some(pm) => glass_ui::icons::themed_icon(c, r, &pm),
            None => app_icon(c, r, self.window_icon(i)),
        }
    }
    pub fn installed_icon(&mut self, idx: usize) -> Option<std::sync::Arc<Pixmap>> {
        // an icon chosen by the user comes first
        if let Some(choice) = glass_ui::glyphs::chosen(&format!("app:{}", self.installed.get(idx)?.id)) {
            let key = format!("glyph:{choice}");
            if let Some(hit) = self.icon_cache.get(&key) {
                return hit.clone();
            }
            let mut c = Canvas::new(128, 128);
            glass_ui::glyphs::tile(&mut c, Rect::new(0.0, 0.0, 128.0, 128.0), &choice);
            let pm = Some(std::sync::Arc::new(c.pm));
            self.icon_cache.insert(key, pm.clone());
            return pm;
        }
        // Glass's own apps always use Glass's icons, whatever the system icon theme has under those names
        if self.installed.get(idx)?.id.starts_with("glass-") {
            return None;
        }
        let name = self.installed.get(idx)?.icon.clone();
        if name.is_empty() {
            return None;
        }
        if let Some(hit) = self.icon_cache.get(&name) {
            return hit.clone();
        }
        if self.icon_budget == 0 {
            return None; // later frames
        }
        self.icon_budget -= 1;
        let roots = self.icon_roots.get_or_insert_with(|| iconload::theme_roots(&iconload::icon_dirs())).clone();
        let (mode, tint) = (self.tokens.icon_style, self.tokens.icon_tint.unwrap_or([90, 160, 255]));
        let pm = iconload::find(&name, &roots).and_then(|p| iconload::load(&p, 128)).map(|pm| std::sync::Arc::new(glass_ui::icons::restyle(&pm, mode, tint)));
        self.icon_cache.insert(name, pm.clone());
        pm
    }
    /// Start the login apps (XDG autostart). Called once by real sessions.
    pub fn run_autostart(&mut self) {
        for argv in crate::apps::autostart(&crate::apps::autostart_dirs()) {
            self.events.push(ShellEvent::Launch { argv });
        }
    }
    pub fn refresh_installed(&mut self) {
        self.installed = crate::apps::scan(&crate::apps::app_dirs());
    }
    pub fn set_external_pid(&mut self, id: u32, pid: u32) {
        if let Some(e) = self.externals.get_mut(&id) {
            e.pid = Some(pid);
        }
    }
    /// Tell which windows are dialogs of which (child, owner). A new dialog is centred on its owner.
    pub fn set_external_parents(&mut self, pairs: &[(u32, u32)]) {
        for (id, e) in self.externals.iter_mut() {
            e.parent = pairs.iter().find(|(c, _)| c == id).map(|(_, p)| *p);
        }
        for &(child, owner) in pairs {
            let rect_of = |d: &Desktop, id: u32| d.windows.iter().find(|w| matches!(w.app, AppKind::External(i) if i == id) && !w.closing).map(|w| w.rect);
            let (Some(c), Some(o)) = (rect_of(self, child), rect_of(self, owner)) else { continue };
            if self.centred_dialogs.insert(child) {
                let (x, y) = (o.x + (o.w - c.w) / 2.0, (o.y + (o.h - c.h) / 2.0).max(0.0));
                if let Some(w) = self.windows.iter_mut().find(|w| matches!(w.app, AppKind::External(i) if i == child)) {
                    w.rect.x = x.max(0.0);
                    w.rect.y = y;
                }
            }
        }
        self.stack_dialogs();
    }
    /// A dialog is never behind the window it belongs to (raising the owner raises its dialogs with it).
    pub fn stack_dialogs(&mut self) {
        for _ in 0..self.windows.len() {
            let mut moved = false;
            for i in 0..self.windows.len() {
                let AppKind::External(id) = self.windows[i].app else { continue };
                let Some(owner) = self.externals.get(&id).and_then(|e| e.parent) else { continue };
                let Some(o) = self.windows.iter().position(|w| matches!(w.app, AppKind::External(p) if p == owner) && !w.closing) else { continue };
                if o > i && o != i {
                    let w = self.windows.remove(i);
                    self.windows.insert(o, w); // after the removal the owner sits at o - 1: this is just above it
                    moved = true;
                    break;
                }
            }
            if !moved {
                break;
            }
        }
    }
    pub fn set_external_app_id(&mut self, id: u32, app_id: &str) {
        if let Some(e) = self.externals.get_mut(&id) {
            e.app_id = app_id.to_string();
            e.keyed = if app_id.starts_with("glass-") { e.pm.as_ref().and_then(|p| p.pixmap()).map(key_out) } else { None };
        }
        // Glass's own apps (installer, Files) rely on the Glass frame and glass background, whatever they negotiated
        if app_id.starts_with("glass-") {
            self.set_external_csd(id, false);
        }
    }
    /// Screen point a window animates from/to: the centre of its taskbar icon, or its own centre.
    pub fn window_anchor(&self, i: usize) -> (f32, f32) {
        let w = &self.windows[i];
        let slots = self.dock_slots();
        let idx = slots.iter().position(|s| match s {
            DockSlot::App(a) => APPS[*a].kind == w.app,
            DockSlot::Pinned(p) => self.windows_of(*p).contains(&i),
            DockSlot::Window(id) => *id == w.id,
            DockSlot::Launcher => false,
        });
        match idx {
            Some(k) => {
                let r = self.dock_item(k);
                (r.x + r.w / 2.0, r.y + r.h / 2.0)
            }
            None => (w.rect.x + w.rect.w / 2.0, w.rect.y + w.rect.h / 2.0),
        }
    }
    pub fn activate_dock_slot(&mut self, slot: DockSlot) {
        match slot {
            DockSlot::Launcher => self.toggle_launcher(),
            DockSlot::App(i) => {
                let kind = APPS[i].kind;
                let idx = self.windows.iter().rposition(|w| w.app == kind && !w.closing);
                if idx.is_none() && self.reveal_kind_elsewhere(kind) {
                    return; // it is running on another desktop: go there
                }
                self.focus_or_toggle(idx, |d| d.open_app(kind));
            }
            DockSlot::Pinned(i) => {
                let ws = self.windows_of(i);
                // prefer the visible-and-top window if any, else the topmost one
                let idx = ws.iter().rev().copied().find(|&k| self.is_active(k)).or_else(|| ws.last().copied());
                if idx.is_none() {
                    let ids: Vec<u32> = self.externals.keys().copied().filter(|&e| self.app_matches(i, e)).collect();
                    if self.reveal_external_elsewhere(|e| ids.contains(&e)) {
                        return; // running on another desktop: go there instead of starting a second copy
                    }
                }
                let argv = self.installed.get(i).map(crate::apps::launch_argv);
                self.focus_or_toggle(idx, |d| {
                    if let Some(a) = argv {
                        d.events.push(ShellEvent::Launch { argv: a });
                    }
                });
            }
            DockSlot::Window(id) => {
                let idx = self.windows.iter().position(|w| w.id == id);
                self.focus_or_toggle(idx, |_| {});
            }
        }
    }
    fn is_active(&self, idx: usize) -> bool {
        self.windows.iter().rposition(|w| !w.closing && !w.minimized) == Some(idx)
    }
    /// Taskbar click on an app: no window -> `start`; minimized -> restore; already in front -> minimize; else raise.
    fn focus_or_toggle(&mut self, idx: Option<usize>, start: impl FnOnce(&mut Desktop)) {
        let Some(i) = idx else { return start(self) };
        if self.windows[i].minimized {
            let mut w = self.windows.remove(i);
            w.minimized = false;
            self.windows.push(w);
        } else if self.is_active(i) {
            self.minimize_at(i);
        } else {
            let w = self.windows.remove(i);
            self.windows.push(w);
        }
    }
    /// Tell clients whose maximized or tiled state changed (ahead of any new size).
    /// Hosted windows nobody can see (minimized).
    pub fn hidden_externals(&self) -> Vec<u32> {
        self.windows.iter().filter(|w| w.minimized).filter_map(|w| if let AppKind::External(id) = w.app { Some(id) } else { None }).collect()
    }
    pub(crate) fn sync_states(&mut self) {
        for w in &self.windows {
            let AppKind::External(id) = w.app else { continue };
            let tiled = w.restore.is_some() && self.snapped.contains_key(&w.id);
            let now = (w.restore.is_some() && !tiled, tiled);
            if let Some(e) = self.externals.get_mut(&id) {
                if e.told != now {
                    e.told = now;
                    self.events.push(ShellEvent::States { id, maximized: now.0, tiled: now.1 });
                }
            }
        }
    }
    fn notify_resized(&mut self, i: usize) {
        self.sync_states();
        if let AppKind::External(id) = self.windows[i].app {
            let size = ext_size_c(self.windows[i].rect, self.externals.get(&id).is_some_and(|e| e.csd));
            if let Some(ext) = self.externals.get_mut(&id) {
                if ext.configured != size {
                    ext.configured = size;
                    self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                }
            }
        }
    }
    pub fn toggle_maximize_at(&mut self, i: usize) {
        if let Some(prev) = self.windows[i].restore.take() {
            // the bar may have moved since it was maximized
            self.windows[i].rect = self.clear_of_bar(prev, self.screen_of(prev));
        } else {
            self.windows[i].restore = Some(self.windows[i].rect);
            self.windows[i].rect = self.work_area_in(self.screen_of(self.windows[i].rect));
        }
        self.snapped.remove(&self.windows[i].id);
        self.notify_resized(i);
    }
    /// Alt+F10: maximize or restore the top window.
    pub fn key_toggle_maximize(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if let Some(i) = self.top_index() {
            self.toggle_maximize_at(i);
        }
    }
    pub fn minimize_at(&mut self, i: usize) {
        self.windows[i].minimized = true;
        self.ui.focus = None;
    }
    /// Alt+F9: minimize the top window (it waits in the dock).
    pub fn key_minimize_window(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if let Some(i) = self.top_index() {
            self.minimize_at(i);
        }
    }
    /// F2: move keyboard focus into the dock (arrows choose, Enter opens, Esc leaves).
    pub fn key_dock_focus(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        self.launcher_open = false;
        self.dock_focus = if self.dock_focus.is_some() { None } else { Some(0) };
    }
    fn top_index(&self) -> Option<usize> {
        self.windows.iter().rposition(|w| !w.closing && !w.minimized)
    }
    /// Ctrl+W: close the top window (external clients are asked to close).
    pub fn key_close_window(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        let Some(i) = self.top_index() else { return };
        match self.windows[i].app {
            AppKind::External(id) => self.events.push(ShellEvent::Close { id }),
            _ => self.windows[i].closing = true,
        }
    }
    /// Alt+Tab / F3: bring the bottom-most window to the front.
    pub fn key_cycle_window(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if let Some(i) = self.windows.iter().position(|w| !w.closing && !w.minimized) {
            if self.windows.iter().filter(|w| !w.closing && !w.minimized).count() > 1 {
                let w = self.windows.remove(i);
                self.windows.push(w);
            }
        }
    }
    /// Alt+arrows: move the top window.
    pub fn key_move_window(&mut self, dx: f32, dy: f32) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if let Some(i) = self.top_index() {
            let top = self.top_inset();
            let r = &mut self.windows[i].rect;
            r.x += dx;
            r.y = (r.y + dy).max(top);
            let screen = self.screen_of(self.windows[i].rect);
            self.keep_window_clear(i, screen);
        }
    }
    /// Alt+Shift+arrows: resize the top window (clamped to the minimum size).
    pub fn key_resize_window(&mut self, dw: f32, dh: f32) {
        if self.input_captured() || self.kiosk {
            return;
        }
        let Some(i) = self.top_index() else { return };
        let (max_w, max_h) = self.room_for(self.windows[i].rect, self.screen_of(self.windows[i].rect));
        let w = &mut self.windows[i];
        w.rect.w = (w.rect.w + dw).min(max_w).max(MIN_W);
        w.rect.h = (w.rect.h + dh).min(max_h).max(MIN_H);
        if let AppKind::External(id) = w.app {
            let size = ext_size_c(w.rect, self.externals.get(&id).is_some_and(|e| e.csd));
            if let Some(ext) = self.externals.get_mut(&id) {
                if ext.configured != size {
                    ext.configured = size;
                    self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                }
            }
        }
    }
    /// Ctrl+S: save the focused Notes window.
    pub fn key_save(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        if let Some(i) = self.windows.iter().rposition(|w| !w.closing) {
            if self.windows[i].app == AppKind::Notes {
                let _ = self.save_notes(i);
            }
        }
    }

    fn window_title(&self, i: usize) -> String {
        let w = &self.windows[i];
        match w.app {
            AppKind::Notes => {
                let name = w.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into());
                format!("Notes — {}{}", name, if w.dirty { " •" } else { "" })
            }
            AppKind::External(id) => self.externals.get(&id).map(|e| e.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Window".into()),
            _ => def(w.app).name.to_string(),
        }
    }

    /// Write a Notes window to disk atomically. Untitled notes go to <data dir>/notes/Untitled[ N].txt.
    pub fn save_notes(&mut self, i: usize) -> Result<std::path::PathBuf, String> {
        let path = match self.windows[i].path.clone() {
            Some(p) => p,
            None => {
                let dir = glass_ui::settings::data_dir().join("notes");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let mut p = dir.join("Untitled.txt");
                let mut n = 2;
                while p.exists() {
                    p = dir.join(format!("Untitled {n}.txt"));
                    n += 1;
                }
                p
            }
        };
        if let Err(e) = atomic_write(&path, self.windows[i].text.as_bytes()) {
            let msg = format!("Could not save: {e}");
            self.notify("Save failed", &msg);
            return Err(msg);
        }
        self.windows[i].path = Some(path.clone());
        self.windows[i].dirty = false;
        self.notify("Saved", &path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        Ok(path)
    }

    /// Load a text file into the Notes window. Refuses (never clobbers) when Notes has unsaved edits.
    pub fn open_file_in_notes(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self.windows.iter().any(|w| w.app == AppKind::Notes && !w.closing && w.dirty) {
            let m = "Notes has unsaved changes. Save first.".to_string();
            self.notify("Can't open file", &m);
            return Err(m);
        }
        let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if md.len() > 1_000_000 {
            let m = "File is larger than 1 MB.".to_string();
            self.notify("Can't open file", &m);
            return Err(m);
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let Ok(text) = String::from_utf8(bytes) else {
            let m = "Not a UTF-8 text file.".to_string();
            self.notify("Can't open file", &m);
            return Err(m);
        };
        self.open_app(AppKind::Notes);
        let w = self.windows.iter_mut().rev().find(|w| w.app == AppKind::Notes && !w.closing).unwrap();
        w.caret = text.chars().count();
        w.text = text;
        w.path = Some(path.to_path_buf());
        w.dirty = false;
        Ok(())
    }

    /// Screenshot helper: fill the Notes window with sample text.
    pub fn type_notes_for_screenshot(&mut self) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.app == AppKind::Notes) {
            w.text = "Readable text on glass\nThe tint only strengthens where the\nbackdrop would make this hard to read.".into();
            w.caret = w.text.chars().count();
        }
    }

    // ---- external (Wayland client) windows ----
    /// Create a window for a new client toplevel.
    pub fn add_external(&mut self, id: u32, title: &str) {
        let n = self.windows.len() as f32;
        let s = self.screen_at(self.ui.mx, self.ui.my);
        let rect = self.fit_rect(Rect::new(s.x + 150.0 + n * 56.0, self.work_bounds_in(s).y + 40.0 + n * 40.0, 480.0 + 2.0 * ext_pad(), 320.0 + title_h() + ext_pad()));
        self.externals.insert(id, ExtSurface { title: title.into(), app_id: String::new(), pm: None, keyed: None, popups: vec![], bscale: 1.0, auto_fs: false, left_fs: false, x11: false, placed: (i32::MIN, 0, 0, 0), csd: false, pid: None, opaque: false, configured: ext_size(rect), told: (false, false), parent: None });
        self.windows.push(Window { id: self.next_id, app: AppKind::External(id), rect, open: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) }, closing: false, text: String::new(), page: 0, path: None, dirty: false, caret: 0, minimized: false, restore: None, fs_restore: None });
        self.next_id += 1;
    }
    /// The content size to configure a new client with.
    pub fn external_content_size(&self, id: u32) -> Option<(u32, u32)> {
        let w = self.windows.iter().find(|w| w.app == AppKind::External(id))?;
        Some(ext_size_c(w.rect, self.externals.get(&id).is_some_and(|e| e.csd)))
    }
    /// A client committed a new buffer (premultiplied RGBA, tightly packed).
    pub fn update_external(&mut self, id: u32, w: u32, h: u32, rgba: Vec<u8>) {
        self.update_external_scaled(id, w, h, rgba, 1.0)
    }
    /// Like `update_external` for a buffer of `w`x`h` physical pixels drawn at `bscale` pixels per logical unit.
    pub fn update_external_scaled(&mut self, id: u32, pw: u32, ph: u32, rgba: Vec<u8>, bscale: f32) {
        self.update_external_image(id, ClientImage::from_rgba(pw, ph, rgba), pw, ph, bscale)
    }
    /// A client committed a new frame: pixels, or surfaces the GPU compositor holds.
    pub fn update_external_image(&mut self, id: u32, image: Option<ClientImage>, pw: u32, ph: u32, bscale: f32) {
        let is_fs = self.windows.iter().any(|x| x.app == AppKind::External(id) && x.fs_restore.is_some());
        let Some(ext) = self.externals.get_mut(&id) else { return };
        let first = ext.pm.is_none();
        let bs = if bscale > 0.0 { bscale } else { 1.0 };
        ext.bscale = bs;
        let csd = ext.csd;
        let (dpad, dtitle) = deco(csd);
        // everything below works in logical units
        let (w, h) = (((pw as f32 / bs).round() as u32).max(1), ((ph as f32 / bs).round() as u32).max(1));
        ext.pm = image;
        // (a fullscreen window has no glass behind it: its picture is not gone through pixel by pixel)
        ext.keyed = if !is_fs && ext.app_id.starts_with("glass-") { ext.pm.as_ref().and_then(|p| p.pixmap()).map(key_out) } else { None };
        let on = self.windows.iter().find(|x| x.app == AppKind::External(id)).map(|x| self.screen_of(x.rect)).unwrap_or_else(|| self.primary());
        let screen_sized = w as f32 >= on.w && h as f32 >= on.h;
        // (a window the app asked to have maximized keeps that size, whatever its first frame measured)
        let maximized = self.windows.iter().any(|x| x.app == AppKind::External(id) && x.restore.is_some());
        if first && !is_fs && !screen_sized && !maximized {
            // the window takes the size of the client's first frame (kept on screen)
            if let Some(i) = self.windows.iter().position(|x| x.app == AppKind::External(id)) {
                let r = self.windows[i].rect;
                let want = Rect::new(r.x, r.y, w as f32 + 2.0 * dpad, h as f32 + dtitle + dpad);
                self.windows[i].rect = self.fit_rect(want);
                let size = ext_size_c(self.windows[i].rect, csd);
                if let Some(ext) = self.externals.get_mut(&id) {
                    ext.configured = size;
                }
                if size != (w, h) {
                    self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 }); // did not fit: ask the client to shrink
                }
            }
        }
        // an app that resized itself (not in answer to a configure): the window follows its new size
        if !first {
            if let Some(i) = self.windows.iter().position(|x| x.app == AppKind::External(id)) {
                let configured = self.externals.get(&id).map(|e| e.configured).unwrap_or((w, h));
                let busy = matches!(&self.drag, Some(d) if d.id == self.windows[i].id);
                // (X11 applications say what size they want; their late frames must not pull the window back and forth)
                let x11 = self.externals.get(&id).is_some_and(|e| e.x11);
                if (w, h) != configured && !busy && !x11 && self.windows[i].restore.is_none() && self.windows[i].fs_restore.is_none() && !screen_sized {
                    let r = self.windows[i].rect;
                    let want = Rect::new(r.x, r.y, w as f32 + 2.0 * dpad, h as f32 + dtitle + dpad);
                    self.windows[i].rect = self.fit_rect(want);
                    let size = ext_size_c(self.windows[i].rect, csd);
                    if let Some(e) = self.externals.get_mut(&id) {
                        e.configured = size;
                    }
                }
            }
        }
        // a screen-sized buffer means borderless fullscreen; a smaller one after that leaves it again
        self.auto_borderless(id, w, h);
    }
    /// Hot corners: the pointer rests in a corner of a screen for a moment and its action runs once. True while waiting.
    fn hot_corner_step(&mut self, dt_ms: f32) -> bool {
        let actions = [self.settings.corner_tl, self.settings.corner_tr, self.settings.corner_bl, self.settings.corner_br];
        if actions.iter().all(|a| *a == 0) || !self.pointer_seen || self.kiosk || self.input_captured() || self.ui.down || self.drag.is_some() {
            self.corner_dwell = None;
            return false;
        }
        let (x, y) = (self.ui.mx, self.ui.my);
        let s = self.screen_at(x, y);
        let (left, right, top, bottom) = (x < s.x + 3.0, x > s.right() - 4.0, y < s.y + 3.0, y > s.bottom() - 4.0);
        let corner = match (left, right, top, bottom) {
            (true, _, true, _) => Some(0),
            (_, true, true, _) => Some(1),
            (true, _, _, true) => Some(2),
            (_, true, _, true) => Some(3),
            _ => None,
        };
        match (corner, self.corner_dwell) {
            (Some(k), _) if actions[k] == 0 => {
                self.corner_dwell = None;
                false
            }
            (Some(k), Some((was, ms, fired))) if was == k => {
                let ms = ms + dt_ms;
                if ms >= 250.0 && !fired {
                    self.corner_dwell = Some((k, ms, true));
                    match actions[k] {
                        1 => self.run_action("overview"),
                        2 => self.run_action("show-desktop"),
                        _ => self.run_action("launcher"),
                    }
                } else {
                    self.corner_dwell = Some((k, ms, fired));
                }
                !fired
            }
            (Some(k), _) => {
                self.corner_dwell = Some((k, 0.0, false));
                true
            }
            (None, _) => {
                self.corner_dwell = None;
                false
            }
        }
    }
    /// A new frame of a window whose pixels stay on the GPU. `true` when only those pixels are new: the desktop's own
    /// picture, which names the surface and not its content, is still right.
    pub fn update_external_gpu(&mut self, id: u32, key: u64, w: u32, h: u32, bscale: f32) -> bool {
        let look = |d: &Desktop| {
            let e = d.externals.get(&id)?;
            let pm = e.pm.as_ref().map(|p| (matches!(p.src, ImageSrc::Gpu(k) if k == key), p.w, p.h))?;
            let win = d.windows.iter().find(|w| w.app == AppKind::External(id))?;
            Some((pm, e.bscale.to_bits(), win.rect.x.to_bits(), win.rect.y.to_bits(), win.rect.w.to_bits(), win.rect.h.to_bits(), win.fs_restore.is_some(), d.events.len()))
        };
        let before = look(self);
        self.update_external_image(id, Some(ClientImage::gpu(key, w, h)), w, h, bscale);
        before.is_some_and(|b| b.0 == (true, w, h)) && before == look(self)
    }
    /// The client draws its own decorations (or stopped doing so): the window rect becomes the content rect.
    pub fn set_external_csd(&mut self, id: u32, on: bool) {
        let Some(e) = self.externals.get_mut(&id) else { return };
        let on = on && !e.app_id.starts_with("glass-");
        if e.csd == on {
            return;
        }
        e.csd = on;
        if let Some(i) = self.windows.iter().position(|x| x.app == AppKind::External(id)) {
            // a maximized, split or fullscreen window keeps its place: the app is given the room the frame had
            if self.windows[i].restore.is_some() {
                return self.notify_resized(i);
            }
            if self.windows[i].fs_restore.is_some() {
                return;
            }
            // keep the content size: swap the frame for no frame (or back)
            let r = self.windows[i].rect;
            let (cw, ch) = ext_size_c(r, !on);
            let (pad, th) = deco(on);
            let want = Rect::new(r.x, r.y, cw as f32 + 2.0 * pad, ch as f32 + th + pad);
            self.windows[i].rect = self.fit_rect(want);
        }
    }
    /// A client-decorated app asked to be moved (the user pressed on its own title bar).
    pub fn begin_client_move(&mut self, id: u32) {
        if !self.ui.down {
            return;
        }
        if let Some(i) = self.windows.iter().position(|x| x.app == AppKind::External(id)) {
            let w = &self.windows[i];
            if w.fs_restore.is_some() {
                return;
            }
            let (wid, r) = (w.id, w.rect);
            self.drag = Some(if w.restore.is_none() {
                Drag { id: wid, kind: DragKind::Move { off_x: self.ui.mx - r.x, off_y: self.ui.my - r.y } }
            } else {
                Drag { id: wid, kind: DragKind::UnmaxMove { sx: self.ui.mx, sy: self.ui.my } }
            });
        }
    }
    /// A client-decorated app asked to be resized (edges are approximated by the bottom-right corner grip).
    pub fn begin_client_resize(&mut self, id: u32) {
        if !self.ui.down {
            return;
        }
        if let Some(w) = self.windows.iter().find(|x| x.app == AppKind::External(id)) {
            if w.restore.is_none() && w.fs_restore.is_none() {
                self.drag = Some(Drag { id: w.id, kind: DragKind::Resize { start_w: w.rect.w, start_h: w.rect.h, mx: self.ui.mx, my: self.ui.my } });
            }
        }
    }
    pub fn set_external_title(&mut self, id: u32, title: &str) {
        if let Some(e) = self.externals.get_mut(&id) {
            e.title = title.into();
        }
    }
    pub fn remove_external(&mut self, id: u32) {
        self.externals.remove(&id);
        for list in self.parked.iter_mut() {
            list.retain(|w| w.app != AppKind::External(id));
        }
        for w in self.windows.iter_mut().filter(|w| w.app == AppKind::External(id)) {
            w.closing = true;
        }
    }
    /// If the pointer is over an external window's content: (client id, surface-local x, y).
    /// Did a pointer movement from `from` to `to` stay on one app's content, with nothing of the shell's reacting to it?
    pub fn pointer_only_moves_in_client(&self, from: (f32, f32), to: (f32, f32)) -> bool {
        if self.drag.is_some() || self.input_captured() || self.launcher_open || self.qs_open || self.power_open || self.ui.down {
            return false;
        }
        match (self.external_under(from.0, from.1), self.external_under(to.0, to.1)) {
            (Some(a), Some(b)) => a.0 == b.0,
            _ => false,
        }
    }
    /// The pointer for a point of the desktop itself (`c`: the picture as last drawn).
    pub fn cursor_shape(&self, c: &Canvas, x: f32, y: f32) -> &'static str {
        if let Some(s) = self.snip_cursor() {
            return if y < 80.0 { "default" } else { s };
        }
        if let Some(d) = &self.drag {
            return if matches!(d.kind, DragKind::Resize { .. }) { "nwse-resize" } else { "grabbing" };
        }
        if let Some(w) = self.topmost_at(x, y).map(|i| &self.windows[i]) {
            if w.restore.is_none() && w.fs_restore.is_none() && grip_rect(w.rect).contains(x, y) && !matches!(w.app, AppKind::External(id) if self.externals.get(&id).is_some_and(|e| e.csd)) {
                return "nwse-resize";
            }
        }
        match c.cursor_at(x, y) {
            // (not behind an open menu or panel, which has its own areas)
            "default" if !(self.ctx.is_some() || self.qs_open) && self.ui.clickable.borrow().iter().any(|r| r.contains(x, y)) => "pointer",
            shape => shape,
        }
    }
    /// Nothing can look different when the pointer goes between these two points: bare wallpaper, with nothing open.
    pub fn pointer_over_nothing(&self, from: (f32, f32), to: (f32, f32)) -> bool {
        if self.drag.is_some() || self.ui.down || self.locked || self.input_captured() || self.modal_overlay() || self.widgets.edit || self.emoji.is_some() || self.spotlight.open.is_some() || self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.tray_popup_open() || self.bt_ui.popup || self.switcher.is_some() || self.overview || !self.toasts.is_empty() {
            return false;
        }
        let bare = |(x, y): (f32, f32)| {
            let b = self.work_bounds_in(self.screen_at(x, y));
            // well inside the work area, so that the taskbar and panels (and their magnification) are not near
            b.inset(40.0).contains(x, y) && self.topmost_at(x, y).is_none() && self.widget_at(x, y).is_none()
        };
        bare(from) && bare(to) && self.windows.iter().all(|w| !w.open.animating())
    }
    /// Must the desktop be drawn again at once because the pointer went between these points (`c`: the picture as last
    /// drawn)? When not, a redraw shortly afterwards is enough for the little that may differ.
    pub fn pointer_changes_picture(&self, c: &Canvas, from: (f32, f32), to: (f32, f32)) -> bool {
        // something follows the pointer
        if self.drag.is_some() || self.ui.down || self.crop_ui.is_some() || self.snip.is_some() || self.widgets.edit {
            return true;
        }
        let magnifies = self.settings.anim_hover == glass_ui::anim::hover::MAGNIFY && self.settings.bar_magnify > 0.0;
        // the screen's edges reveal hidden bars
        let edge = |(x, y): (f32, f32)| {
            let s = self.screen_at(x, y);
            x < s.x + 3.0 || y < s.y + 3.0 || x > s.right() - 4.0 || y > s.bottom() - 4.0
        };
        let under = |(x, y): (f32, f32)| {
            let clickable = self.ui.clickable.borrow().iter().enumerate().filter(|(_, r)| r.contains(x, y)).fold(0u64, |h, (i, _)| h.wrapping_mul(1_000_003) ^ (i as u64 + 1));
            (c.areas_at(x, y), clickable, self.topmost_at(x, y), self.bar_contains(x, y))
        };
        (magnifies && (self.bar_contains(from.0, from.1) || self.bar_contains(to.0, to.1))) || edge(to) || under(from) != under(to)
    }
    pub fn external_under(&self, x: f32, y: f32) -> Option<(u32, f32, f32)> {
        // the taskbar only takes the pointer where it is actually drawn (not over a fullscreen app, not in a kiosk)
        let dock_hit = !self.kiosk && self.fullscreen_top().is_none() && self.bar_contains(x, y);
        if self.input_captured() || self.modal_overlay() || self.emoji.is_some() || self.spotlight.open.is_some() || self.launcher_open || self.qs_open || self.power_open || self.calendar_open || self.ctx.is_some() || self.tray_popup_open() || self.bt_ui.popup || self.switcher.is_some() || dock_hit || self.toast_under(x, y) {
            return None;
        }
        if let Some(p) = self.or_under(x, y).or_else(|| self.popup_under(x, y)) {
            return Some(p);
        }
        if let Some(i) = self.fullscreen_on(self.screen_at(x, y)) {
            let w = &self.windows[i];
            if let AppKind::External(id) = w.app {
                let (ox, oy) = self.ext_origin(w);
                return Some((id, x - ox, y - oy));
            }
        }
        let w = &self.windows[self.topmost_at(x, y)?];
        match w.app {
            AppKind::External(id) => {
                let (pad, th) = deco(self.externals.get(&id).is_some_and(|e| e.csd));
                (y >= w.rect.y + th).then(|| (id, x - (w.rect.x + pad), y - (w.rect.y + th)))
            }
            _ => None,
        }
    }
    /// The external client that should receive keyboard input (top window), if any.
    pub fn top_external(&self) -> Option<u32> {
        match self.windows.iter().rev().find(|w| !w.closing && !w.minimized)?.app {
            AppKind::External(id) => Some(id),
            _ => None,
        }
    }
    fn draw_external(&mut self, c: &mut Canvas, content: Rect, id: u32) {
        let t = self.tokens.clone();
        let pad = ext_pad();
        let area = Rect::new(content.x + pad, content.y, content.w - 2.0 * pad, content.h - pad);
        // the inner surface follows the frame: radius = frame radius minus the padding, never sharper than 6 px
        let rad = (t.radius_window - pad).clamp(0.0, 26.0);
        let Some(ext) = self.externals.get(&id) else { return };
        let glass_app = ext.keyed.is_some() && !t.opaque;
        if glass_app {
            // a faint inset card: the app's background is keyed out, so the glass shows through it
            c.fill_rrect(area, rad, t.wash(10));
            c.stroke_rrect(area.inset(0.5), rad, 1.0, t.wash(22));
        } else {
            // (alpha 254, not 255: the canvas blends a big see-through box in a straight loop, but a solid one takes
            // the slow path fill: 4 ms against 1 ms for a large window, on every frame of a move)
            let mut back = if t.opaque { t.opaque_surface } else { [18, 20, 30, 255] };
            back[3] = back[3].min(254);
            c.fill_rrect(area, rad, back);
        }
        let keyed = if glass_app { ext.keyed.as_ref() } else { None };
        let pm = match (keyed, ext.pm.as_ref()) {
            (Some(k), _) => k,
            (None, Some(img)) => match img.pixmap() {
                Some(p) => p,
                None => {
                    // drawn by the GPU compositor from the client's textures, clipped to the window's content
                    let (img, bs) = (img.clone(), ext.bscale);
                    c.push_clip_rounded(area, rad);
                    img.draw(c, content.x + pad, content.y, c.scale() / bs, rad);
                    c.pop_clip();
                    return;
                }
            },
            (None, None) => return,
        };
        let (cw, ch) = ext_size(Rect::new(content.x, content.y - title_h(), content.w, content.h + title_h()));
        let bs = ext.bscale;
        let (x, y) = (content.x + pad, content.y);
        let (pcw, pch) = ((cw as f32 * bs).round() as u32, (ch as f32 * bs).round() as u32);
        let crop;
        let img = if pm.width() <= pcw && pm.height() <= pch {
            pm
        } else if let Some(r) = tiny_skia::IntRect::from_xywh(0, 0, pm.width().min(pcw), pm.height().min(pch)) {
            match pm.clone_rect(r) {
                Some(cr) => {
                    crop = cr;
                    &crop
                }
                None => return,
            }
        } else {
            return;
        };
        let k = c.scale() / bs;
        c.draw_image_k(x, y, img, k, rad);
        if !t.opaque {
            c.stroke_rrect(area.inset(0.5), rad, 1.0, t.wash(if t.dark { 18 } else { 30 }));
        }
    }

    pub fn toggle_launcher(&mut self) {
        if self.input_captured() || self.kiosk {
            return;
        }
        self.launcher_open = !self.launcher_open;
        self.power_open = false;
        self.query.clear();
        self.launcher_sel = 0;
        self.launcher_row0 = 0;
        (self.launcher_wheel_acc, self.launcher_bar_drag) = (0.0, false);
        if self.launcher_open && self.external_launch {
            self.installed = crate::apps::scan(&crate::apps::app_dirs());
        }
    }

    // ---- layout ----
    pub fn launcher_rect(&self) -> Rect {
        let b = self.work_bounds();
        Rect::new(b.x + (b.w - 640.0) / 2.0, b.y + ((b.h - 440.0) * 0.3).max(12.0), 640.0, 440.0)
    }
    /// Built-in apps first, then installed applications, filtered by the search query (case-insensitive substring).
    pub fn launcher_entries(&self) -> Vec<LauncherEntry> {
        let q = self.query.to_lowercase();
        let mut v: Vec<LauncherEntry> = vec![];
        // like Spotlight / the Start menu: typed maths and web addresses get their own result first
        if let Some(r) = extras::eval_expr(&self.query) {
            v.push(LauncherEntry { name: format!("{} = {}", self.query.trim(), extras::format_number(r)), icon: Icon::Generic, target: LaunchTarget::Calc(extras::format_number(r)), app: None });
        } else if let Some(url) = extras::as_web_address(&self.query) {
            v.push(LauncherEntry { name: format!("Open {}", self.query.trim()), icon: Icon::Generic, target: LaunchTarget::Url(url), app: None });
        }
        v.extend(APPS
            .iter()
            .filter(|a| a.name.to_lowercase().contains(&q))
            .map(|a| LauncherEntry { name: a.name.to_string(), icon: a.icon, target: LaunchTarget::Builtin(a.kind), app: None }));
        if self.external_launch {
            v.extend(
                self.installed
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.name.to_lowercase().contains(&q))
                    .map(|(i, a)| LauncherEntry { name: a.name.clone(), icon: Icon::Generic, target: LaunchTarget::Installed(crate::apps::launch_argv(a)), app: Some(i) }),
            );
        }
        v
    }
    /// Where the grid's scroll bar is (when there are more apps than fit).
    pub fn launcher_scrollbar(&self) -> Rect {
        let r = self.launcher_rect();
        Rect::new(r.right() - 17.0, r.y + 84.0, 6.0, LAUNCHER_ROWS as f32 * 104.0 - 4.0)
    }
    /// Screen rect of the tile at visible slot `slot` (0-based within the visible grid).
    pub fn launcher_tile(&self, slot: usize) -> Rect {
        let r = self.launcher_rect();
        let (col, row) = (slot % LAUNCHER_COLS, slot / LAUNCHER_COLS);
        Rect::new(r.x + 30.0 + col as f32 * 116.0, r.y + 84.0 + row as f32 * 104.0, 108.0, 100.0)
    }
    /// Indices (into `launcher_entries`) currently visible in the grid.
    fn launcher_visible(&self, n: usize) -> std::ops::Range<usize> {
        let start = self.launcher_row0 * LAUNCHER_COLS;
        start.min(n)..(start + LAUNCHER_COLS * LAUNCHER_ROWS).min(n)
    }
    /// The first row shown.
    pub fn launcher_first_row(&self) -> usize {
        self.launcher_row0
    }
    /// Scroll the grid so that `row` is at the top (as far as there are rows), keeping the selection in view.
    fn launcher_scroll_to(&mut self, row: usize) {
        let n = self.launcher_entries().len();
        let last = n.div_ceil(LAUNCHER_COLS).saturating_sub(LAUNCHER_ROWS);
        self.launcher_row0 = row.min(last);
        let sel_row = self.launcher_sel / LAUNCHER_COLS;
        let col = self.launcher_sel % LAUNCHER_COLS;
        let want = sel_row.clamp(self.launcher_row0, self.launcher_row0 + LAUNCHER_ROWS - 1);
        if want != sel_row {
            self.launcher_sel = (want * LAUNCHER_COLS + col).min(n.saturating_sub(1));
        }
    }
    /// The wheel (or two fingers) over the open launcher.
    pub(super) fn launcher_wheel(&mut self, lines: f32) {
        if lines * self.launcher_wheel_acc < 0.0 {
            self.launcher_wheel_acc = 0.0; // changing direction starts afresh
        }
        self.launcher_wheel_acc += lines;
        // one row per wheel notch
        let rows = self.launcher_wheel_acc.trunc();
        if rows != 0.0 {
            self.launcher_wheel_acc -= rows;
            let to = (self.launcher_row0 as i64 + rows as i64).max(0) as usize;
            self.launcher_scroll_to(to);
        }
    }
    fn launcher_clamp(&mut self, n: usize) {
        self.launcher_sel = self.launcher_sel.min(n.saturating_sub(1));
        let row = self.launcher_sel / LAUNCHER_COLS;
        if row < self.launcher_row0 {
            self.launcher_row0 = row;
        } else if row >= self.launcher_row0 + LAUNCHER_ROWS {
            self.launcher_row0 = row + 1 - LAUNCHER_ROWS;
        }
    }
    pub fn activate_entry(&mut self, e: LauncherEntry) {
        self.launcher_open = false;
        match e.target {
            LaunchTarget::Builtin(k) => self.open_app(k),
            LaunchTarget::Installed(argv) => self.events.push(ShellEvent::Launch { argv }),
            LaunchTarget::Url(u) => {
                self.open_url(&u);
            }
            LaunchTarget::Calc(r) => {
                self.notify(&format!("= {r}"), &format!("{}", self.query.trim()));
            }
        }
    }

    pub fn open_app(&mut self, kind: AppKind) {
        // Re-focus an existing window instead of stacking duplicates.
        if let Some(i) = self.windows.iter().position(|w| w.app == kind && !w.closing) {
            let mut w = self.windows.remove(i);
            w.minimized = false;
            self.windows.push(w);
            return;
        }
        let d = def(kind);
        let n = self.windows.len() as f32;
        // on the screen the pointer is on
        let s = self.screen_at(self.ui.mx, self.ui.my);
        let rect = self.fit_rect(Rect::new(s.x + 150.0 + n * 56.0, self.work_bounds_in(s).y + 40.0 + n * 40.0, d.size.0, d.size.1));
        self.windows.push(Window { id: self.next_id, app: kind, rect, open: Spring { target: 1.0, ..Spring::new(0.0, SPRING_POP) }, closing: false, text: String::new(), page: self.default_settings_page, path: None, dirty: false, caret: 0, minimized: false, restore: None, fs_restore: None });
        self.next_id += 1;
    }

    /// Height of the shell's title bar on window `i` (zero for apps with client-side decorations).
    pub(super) fn title_height_of(&self, i: usize) -> f32 {
        match self.windows[i].app {
            AppKind::External(id) if self.externals.get(&id).is_some_and(|e| e.csd) => 0.0,
            _ => title_h(),
        }
    }
    fn topmost_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.windows.len()).rev().find(|&i| !self.windows[i].closing && !self.windows[i].minimized && self.windows[i].rect.contains(x, y))
    }

    fn handle_pointer(&mut self) {
        // a taskbar item being held or dragged
        self.update_dock_drag();
        let (mx, my) = (self.ui.mx, self.ui.my);
        if self.input_captured() || self.kiosk {
            self.rclicked = false;
            return;
        }
        self.handle_right_click();
        if self.modal_overlay() {
            // an open menu is used (or dismissed) first
            if self.ui.clicked && self.ctx.is_some() {
                self.ctx_click();
            }
            return; // the widget editor / overview own the pointer
        }
        // continue drags
        let under = self.screen_at(mx, my);
        let min_y = self.work_bounds_in(under).y;
        let moving = self.drag.as_ref().filter(|_| self.ui.down).map(|d| (d.id, matches!(d.kind, DragKind::Resize { .. })));
        let room = moving.and_then(|(id, _)| self.windows.iter().find(|w| w.id == id)).map(|w| self.room_for(w.rect, self.screen_of(w.rect)));
        if let Some(d) = &self.drag {
            if !self.ui.down {
                let released = self.drag.take();
                if let (Some(dr), Some((l, z))) = (released, self.snap_preview.take()) {
                    if let Some(i) = self.windows.iter().position(|w| w.id == dr.id) {
                        // on the screen where the window was let go
                        if self.snap_preview_max {
                            if self.windows[i].restore.is_none() {
                                self.windows[i].restore = Some(self.windows[i].rect);
                                self.windows[i].rect = self.work_area_in(under);
                                self.snapped.remove(&self.windows[i].id);
                                self.notify_resized(i);
                            }
                        } else {
                            self.snap_window_on(i, l, z, under);
                        }
                    }
                }
                self.snap_preview = None;
                self.snap_preview_max = false;
            } else if let Some(win) = self.windows.iter_mut().find(|w| w.id == d.id) {
                match d.kind {
                    DragKind::Move { off_x, off_y } => {
                        win.rect.x = mx - off_x;
                        win.rect.y = (my - off_y).max(min_y);
                    }
                    DragKind::UnmaxMove { sx, sy } => {
                        if (mx - sx).hypot(my - sy) > 6.0 {
                            if let Some(prev) = win.restore.take() {
                                // keep the pointer at the same fraction of the title bar
                                let frac = ((sx - win.rect.x) / win.rect.w.max(1.0)).clamp(0.05, 0.95);
                                win.rect = Rect::new(mx - prev.w * frac, my - 20.0, prev.w, prev.h);
                                let (off_x, off_y) = (mx - win.rect.x, my - win.rect.y);
                                let id = win.id;
                                self.notify_resized(self.windows.iter().position(|w| w.id == id).unwrap());
                                self.drag = Some(Drag { id, kind: DragKind::Move { off_x, off_y } });
                            }
                        }
                    }
                    DragKind::Resize { start_w, start_h, mx: sx, my: sy } => {
                        let (max_w, max_h) = room.unwrap_or((f32::MAX, f32::MAX));
                        win.rect.w = (start_w + mx - sx).min(max_w).max(MIN_W);
                        win.rect.h = (start_h + my - sy).min(max_h).max(MIN_H);
                        if let AppKind::External(eid) = win.app {
                            let size = ext_size_c(win.rect, self.externals.get(&eid).is_some_and(|e| e.csd));
                            if let Some(ext) = self.externals.get_mut(&eid) {
                                if ext.configured != size {
                                    ext.configured = size;
                                    self.events.push(ShellEvent::Configure { id: eid, w: size.0, h: size.1 });
                                }
                            }
                        }
                    }
                }
            }
        }
        // a window being carried stops at the taskbar
        if let Some((id, false)) = moving {
            if let Some(i) = self.windows.iter().position(|w| w.id == id && w.restore.is_none()) {
                self.keep_window_clear(i, under);
            }
        }
        if !self.ui.clicked {
            return;
        }
        if self.switcher_click() || self.ctx_click() || self.snap_click() {
            return;
        }
        if self.tray_pointer(crate::tray::Click::Primary) {
            self.ui.clicked = false;
            return;
        }
        if self.bt_click() {
            self.ui.clicked = false;
            return;
        }
        if self.bt_ui.popup {
            return; // clicks inside belong to the pop-up's own widgets
        }
        if self.toast_click(mx, my) {
            self.ui.clicked = false;
            return;
        }
        // a press anywhere else only closes the power menu
        if self.power_open && !self.power_menu_rect().contains(mx, my) && !self.power_rect().contains(mx, my) {
            self.power_open = false;
            self.ui.clicked = false;
            return;
        }
        if self.power_open && self.power_menu_rect().contains(mx, my) {
            return; // clicks inside belong to the menu
        }
        if self.has_panel() && self.panel_left_rect().contains(mx, my) {
            if self.settings.bar_style == 2 {
                self.toggle_launcher();
            } else {
                self.toggle_overview();
            }
            self.ui.clicked = false;
            return;
        }
        if self.has_panel() && self.panel_rect().contains(mx, my) && !self.clock_rect().contains(mx, my) && !self.qs_button_rect().contains(mx, my) && !self.power_rect().contains(mx, my) {
            self.ui.clicked = false; // the rest of the panel is just a surface
            return;
        }
        if self.show_desktop_rect().contains(mx, my) {
            self.toggle_show_desktop();
            self.ui.clicked = false;
            return;
        }
        if self.power_rect().contains(mx, my) {
            self.toggle_power_menu();
            self.ui.clicked = false;
            return;
        }
        if self.clock_rect().contains(mx, my) && !self.calendar_rect().contains(mx, my) {
            self.toggle_calendar();
            self.ui.clicked = false;
            return;
        }
        if self.calendar_open {
            if !self.calendar_rect().contains(mx, my) {
                self.calendar_open = false;
                self.power_open = false;
                self.ui.clicked = false;
            }
            return; // clicks inside belong to the panel's own widgets
        }
        if self.qs_button.contains(mx, my) {
            self.toggle_quick_settings();
            self.ui.clicked = false;
            return;
        }
        if self.qs_open {
            if !self.qs_rect().contains(mx, my) {
                self.qs_open = false;
                self.power_menu = false;
                self.ui.clicked = false;
            }
            return; // clicks inside belong to the panel's own widgets
        }
        if self.launcher_open {
            let lr = self.launcher_rect();
            if lr.contains(mx, my) {
                if Rect::new(lr.x + 24.0, lr.y + 24.0, lr.w - 48.0, 44.0).contains(mx, my) {
                    let query = self.query.clone();
                    self.caret("launcher").press(&query, mx, false);
                }
                let entries = self.launcher_entries();
                let vis = self.launcher_visible(entries.len());
                let bar = self.launcher_scrollbar();
                if entries.len() > LAUNCHER_COLS * LAUNCHER_ROWS && Rect::new(bar.x - 8.0, bar.y, bar.w + 14.0, bar.h).contains(mx, my) {
                    self.launcher_bar_drag = true;
                } else if let Some(slot) = (0..vis.len()).find(|&s| self.launcher_tile(s).contains(mx, my)) {
                    self.activate_entry(entries[vis.start + slot].clone());
                }
            } else {
                self.launcher_open = false;
            }
            self.ui.clicked = false;
            return;
        }
        if self.dock_rect().contains(mx, my) {
            let slots = self.dock_slots();
            for (i, slot) in slots.iter().enumerate() {
                if self.dock_item(i).contains(mx, my) {
                    self.press_dock(*slot);
                    break;
                }
            }
            self.ui.clicked = false;
            return;
        }
        if let Some(i) = self.topmost_at(mx, my) {
            let win = self.windows.remove(i);
            let r = win.rect;
            let id = win.id;
            let is_fs = win.fs_restore.is_some() || matches!(win.app, AppKind::External(eid) if self.externals.get(&eid).is_some_and(|e| e.csd));
            self.windows.push(win);
            let top = self.windows.len() - 1;
            if is_fs {
                // fullscreen or client-side decorations: no shell title bar, buttons or grips; the click belongs to the app
            } else if minimize_rect(r).contains(mx, my) && my < r.y + title_h() {
                self.minimize_at(top);
                self.ui.clicked = false;
            } else if maximize_rect(r).contains(mx, my) && my < r.y + title_h() {
                self.toggle_maximize_at(top);
                self.ui.clicked = false;
            } else if close_rect(r).contains(mx, my) {
                match self.windows.last().unwrap().app {
                    // external clients are asked to close; the window goes away when they do
                    AppKind::External(eid) => self.events.push(ShellEvent::Close { id: eid }),
                    _ => self.windows.last_mut().unwrap().closing = true,
                }
                self.ui.clicked = false;
            } else if grip_rect(r).contains(mx, my) && self.windows[top].restore.is_none() {
                self.drag = Some(Drag { id, kind: DragKind::Resize { start_w: r.w, start_h: r.h, mx, my } });
                self.ui.clicked = false;
            } else if my < r.y + title_h() {
                let now = self.clock_ms;
                if self.last_title_click.0 == id && now - self.last_title_click.1 < 400.0 {
                    self.toggle_maximize_at(top); // double-click the title bar
                    self.last_title_click = (0, -1e9);
                } else {
                    self.last_title_click = (id, now);
                    if self.windows[top].restore.is_none() {
                        self.drag = Some(Drag { id, kind: DragKind::Move { off_x: mx - r.x, off_y: my - r.y } });
                    } else {
                        self.drag = Some(Drag { id, kind: DragKind::UnmaxMove { sx: mx, sy: my } });
                    }
                }
                self.ui.clicked = false;
            }
            // else: content click stays available to widgets
        } else {
            self.ui.focus = None;
        }
    }

    // ---- frame ----
    /// Process pending input, advance animation by dt_ms, and draw. Returns true while animating.
    pub fn frame(&mut self, dt_ms: f32, c: &mut Canvas) -> bool {
        self.stack_dialogs();
        let tapped = self.press_is_heard();
        self.ui.waves = self.settings.slider_waves && !self.settings.reduced_motion;
        self.tick_mode_confirm(dt_ms);
        self.settle_volume();
        let animating = self.draw_frame(dt_ms, c) || self.hot_corner_step(dt_ms) || self.ui.waving() || self.pending_volume.is_some() || self.spotlight_waiting() || self.mode_confirm.is_some();
        self.sound_frame(tapped);
        animating
    }
    fn draw_frame(&mut self, dt_ms: f32, c: &mut Canvas) -> bool {
        c.clear_cursor_areas();
        self.ui.clickable.borrow_mut().clear();
        self.poll_font_job();
        self.poll_net();
        self.poll_screencast();
        self.poll_tasks();
        self.poll_drives();
        self.track_pages();
        // waiting for a new shortcut ends when its page is left
        if self.recording.is_some() && !self.windows.last().is_some_and(|w| w.app == AppKind::Settings && w.page == P_SHORTCUTS && !w.minimized && !w.closing) {
            self.recording = None;
        }
        let gaps = (self.settings.win_gap_edge, self.settings.win_gap_bar, self.settings.win_gap_split);
        if gaps != self.fitted_gaps {
            self.fitted_gaps = gaps;
            self.refit_windows();
        }
        c.set_font_family(&self.settings.font_family);
        // physical canvas -> UI scale -> logical size the layout works in
        self.phys = (c.pm.width(), c.pm.height());
        let layout = self.screen_layout();
        if layout.is_none() {
            self.display.width = self.phys.0;
            self.display.height = self.phys.1;
        }
        // a scale change takes effect when the pointer is released, so dragging the slider that changes it stays stable
        if !self.ui.down || !self.scale_ready {
            self.scale = layout.as_ref().map(|l| l.scale).unwrap_or_else(|| self.display.effective_scale(&self.settings));
            self.scale_ready = true;
        }
        c.set_scale(self.scale);
        let held = self.hold_input_for_dropdown();
        let under_peek = self.hold_pointer_over_peek();
        let under_dialog = self.hold_input_for_dialog();
        let (lw, lh) = layout.as_ref().map(|l| l.size).unwrap_or_else(|| self.display.logical(self.scale));
        let screens = layout.as_ref().map(|l| l.screens.clone()).unwrap_or_default();
        let moved = (!self.ui.down) && screens != self.screens;
        if moved {
            self.screens = screens;
            self.wallpaper = None;
        }
        if (lw as f32, lh as f32) != (self.w, self.h) {
            self.resize(lw, lh);
        } else if moved {
            self.refit_windows();
        }
        glass_ui::tokens::set_density(self.settings.density);
        glass_ui::tokens::set_title_base(self.settings.title_height);
        self.tokens = Tokens::from_settings(&self.settings);
        c.icon_tint = self.tokens.icon_tint;
        c.icon_style = self.tokens.icon_style;
        if self.icon_tint_key != (self.tokens.icon_style, self.tokens.icon_tint) {
            // the icon style changed: themed icons are recoloured as they are loaded again
            self.icon_tint_key = (self.tokens.icon_style, self.tokens.icon_tint);
            self.icon_cache.clear();
        }
        // keep the link helpers (xdg-open shim + browser file) in step with the chosen browser
        if self.external_launch {
            let key = (self.settings.default_browser.clone(), self.installed.len());
            if key != self.helpers_key {
                self.helpers_key = key;
                let _ = crate::links::install_helpers(&self.settings, &self.installed);
            }
        }
        self.sync_states();
        BUTTONS_LEFT.store(self.settings.win_buttons_left, std::sync::atomic::Ordering::Relaxed);
        BUTTON_SIZE_BITS.store(self.settings.win_button_size.to_bits(), std::sync::atomic::Ordering::Relaxed);
        self.icon_budget = 8;
        let want_pad = self.tokens.win_pad.round();
        if (ext_pad() - want_pad).abs() > 0.01 {
            EXT_PAD_BITS.store(want_pad.to_bits(), std::sync::atomic::Ordering::Relaxed);
            // the content area changed: tell every hosted app its new size
            for w in self.windows.iter().filter(|w| matches!(w.app, AppKind::External(_))) {
                if let AppKind::External(id) = w.app {
                    let size = ext_size_c(w.rect, self.externals.get(&id).is_some_and(|e| e.csd));
                    if let Some(e) = self.externals.get_mut(&id) {
                        e.configured = size;
                    }
                    self.events.push(ShellEvent::Configure { id, w: size.0, h: size.1 });
                }
            }
        }
        let instant = self.tokens.reduced_motion;
        glass_ui::anim::set_motion(self.settings.anim_speed, self.settings.anim_bounce);
        let win_fx = self.settings.anim_window;
        self.tokens.anim_ms = if instant { 0.0 } else { 180.0 };
        self.clock_ms += dt_ms;
        // the taskbar moved or changed size: keep windows clear of it
        let ins = self.insets();
        if ins != self.last_insets {
            self.last_insets = ins;
            self.refit_windows();
        }
        self.poll_services();
        self.ensure_desks();
        let fs_now = self.fullscreen_top().is_some();
        self.idle_lock(dt_ms, fs_now);
        self.idle_power(fs_now || self.idle_inhibit);
        self.follow_lid_setting();
        let mut hide_anim = self.update_autohide(dt_ms, instant);
        c.text_scale = [0.9, 1.0, 1.15][self.settings.text_scale.min(2)];
        self.step_toasts(dt_ms, instant);
        // keyboard routing for launcher
        if self.launcher_open {
            let before = self.query.clone();
            for e in std::mem::take(&mut self.ui.edits) {
                use glass_ui::edit::Key as K;
                // the arrows, Home and End move among the applications
                if matches!(&e, glass_ui::ui::TextEdit::Key(k, _) if !matches!(k, K::Backspace | K::Delete | K::Char(_))) {
                    continue;
                }
                let o = boxes::apply(self.carets.entry("launcher".into()).or_default(), &mut self.query, e, 200, false);
                self.clipboard_of(o);
            }
            if self.query != before {
                self.launcher_sel = 0;
                self.launcher_row0 = 0;
            }
            let n = self.launcher_entries().len();
            let sel = self.launcher_sel;
            if self.ui.nav_left {
                self.launcher_sel = sel.saturating_sub(1);
            }
            if self.ui.nav_right {
                self.launcher_sel = sel + 1;
            }
            if self.ui.nav_up && sel >= LAUNCHER_COLS {
                self.launcher_sel = sel - LAUNCHER_COLS;
            }
            if self.ui.nav_down {
                self.launcher_sel = sel + LAUNCHER_COLS;
            }
            if self.ui.nav_down && sel + LAUNCHER_COLS >= n {
                self.launcher_sel = n.saturating_sub(1).max(sel); // stay on the last row's last item
            }
            self.launcher_clamp(n);
            if self.ui.activate {
                if let Some(e) = self.launcher_entries().get(self.launcher_sel).cloned() {
                    self.activate_entry(e);
                }
            }
            self.ui.typed.clear();
            self.ui.backspace = false;
            self.ui.activate = false;
        }
        if let Some(i) = self.dock_focus {
            let left = self.dock_left();
            let (prev, next) = (self.ui.nav_left || (left && self.ui.nav_up), self.ui.nav_right || (left && self.ui.nav_down) || (!left && self.ui.nav_down));
            let prev = prev || (!left && self.ui.nav_up);
            let mut j = i;
            if prev {
                j = i.saturating_sub(1);
            }
            if next {
                j = (i + 1).min(self.dock_slots().len() - 1);
            }
            self.dock_focus = Some(j);
            if self.ui.activate {
                self.dock_focus = None;
                if let Some(slot) = self.dock_slots().get(j).copied() {
                    self.activate_dock_slot(slot);
                }
            }
            // the dock owns the keyboard while focused
            self.ui.typed.clear();
            self.ui.activate = false;
            self.ui.backspace = false;
            self.ui.nav_left = false;
            self.ui.nav_right = false;
            self.ui.nav_up = false;
            self.ui.nav_down = false;
        }
        self.handle_pointer();
        let mut animating = hide_anim;
        hide_anim = false;
        let _ = hide_anim;
        // liquid stretch while dragging: the scale follows window speed through a spring
        let speed = match &self.drag {
            Some(d) if matches!(d.kind, DragKind::Move { .. }) => self.windows.iter().find(|w| w.id == d.id).map(|w| {
                let v = ((w.rect.x - self.drag_prev.0).powi(2) + (w.rect.y - self.drag_prev.1).powi(2)).sqrt();
                self.drag_prev = (w.rect.x, w.rect.y);
                v
            }),
            _ => None,
        };
        self.drag_stretch.target = 1.0 + speed.map(|v| (v * 0.003).min(0.05)).unwrap_or(0.0);
        self.drag_stretch.step(dt_ms, instant);
        animating |= self.drag_stretch.animating();
        animating |= self.step_drag_fx(dt_ms, instant);

        let fs = self.fullscreen_top();
        if let Some(sv) = &self.services {
            sv.set_paused(fs.is_some()); // game mode: no background polling while a window is fullscreen
        }
        self.direct_ok = self.compute_direct();
        if fs.is_none() || self.locked {
            self.draw_wallpaper(c);
        }
        if self.tick_animated(fs.is_some()) {
            animating = true;
        }
        if self.screen_off() {
            // the screen is dark: nothing to draw, nothing to listen to
            self.ui.ids.clear();
            c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
            c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 255]);
            c.end_layer();
            self.direct_ok = false;
            self.media_wanted = (false, false);
            self.tick_media();
            self.ui.end_frame();
            return false;
        }
        if self.locked {
            // locked: the wallpaper and the lock screen, nothing else
            self.ui.ids.clear();
            c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
            let a = self.draw_lock(c, dt_ms);
            c.end_layer();
            self.dropdown = None;
            self.peek = Default::default();
            self.media_wanted = (false, false);
            self.tick_media();
            self.draw_dim(c);
            self.ui.end_frame();
            return a;
        }
        self.tick_updates();
        self.tick_printers();
        self.tick_spotlight();
        self.media_wanted = (false, false);
        if fs.is_none() && !self.kiosk {
            self.notes_pointer();
            animating |= self.draw_widgets(c, dt_ms);
            c.background_layers = c.layers.len();
            animating |= self.tick_stickies();
        }
        self.tick_media();

        // Keyboard focus belongs to a window: switching the active window clears it.
        let active = self.windows.iter().rev().find(|w| !w.closing && !w.minimized).map(|w| w.id);
        if active != self.last_top {
            self.ui.focus = None;
            self.last_top = active;
        }
        let hover_win = if self.modal_overlay() || self.launcher_open || self.qs_open || self.power_open || self.bar_contains(self.ui.mx, self.ui.my) { None } else { self.topmost_at(self.ui.mx, self.ui.my) };
        let top_id = self.windows.last().map(|w| w.id);
        let moving = self.moving_window();
        if !moving {
            self.win_cache.clear();
        }
        for i in 0..self.windows.len() {
            let mut tw = self.windows[i].open;
            if self.windows[i].closing || self.windows[i].minimized {
                // closing/minimizing must never bounce past zero: critically damped spring
                tw.target = 0.0;
                (tw.omega, tw.zeta) = SPRING_SMOOTH;
            } else {
                tw.target = 1.0;
                if tw.omega == SPRING_SMOOTH.0 {
                    (tw.omega, tw.zeta) = SPRING_POP; // restoring from the dock pops back
                }
            }
            tw.step(dt_ms, instant || win_fx == glass_ui::anim::effect::NONE);
            self.windows[i].open = tw;
            animating |= tw.animating();
            let e = tw.x; // may overshoot 1.0 slightly (lively pop)
            let eu = tw.unit();
            if self.windows[i].minimized && tw.x <= 0.004 {
                continue; // fully minimized: nothing to draw
            }
            if self.screens.len() > 1 {
                // each screen has its own fullscreen window; what lies beneath it is not drawn
                if self.hidden_by_fullscreen(i) {
                    continue;
                }
                if self.fullscreen_on(self.screen_of(self.windows[i].rect)) == Some(i) {
                    self.draw_fullscreen(c, i);
                    continue;
                }
            } else if let Some(f) = fs {
                // a fullscreen window owns the screen: nothing else is drawn (and nothing at all on the direct path)
                if i == f && !self.direct_ok {
                    self.draw_fullscreen(c, i);
                }
                continue;
            }
            let wid = self.windows[i].id;
            let is_top = Some(wid) == top_id;
            let (smx, smy, sclk) = (self.ui.mx, self.ui.my, self.ui.clicked);
            if hover_win != Some(i) {
                self.ui.mx = -1000.0;
                self.ui.my = -1000.0;
                self.ui.clicked = false;
            }
            self.ui.ids.clear();
            let rec = c.recording;
            // carried: drawn as the chosen effect has it (the window itself is where it is)
            let look = self.drag_look(wid);
            let real = self.windows[i].rect;
            // drawn on whole screen pixels: a pointer (or touchpad) moves in fractions of a pixel, and a window drawn
            // between pixels is blurred and has every pixel of it change from one frame to the next
            let sc_ = self.scale.max(0.01);
            let snap = |v: f32| (v * sc_).round() / sc_;
            self.windows[i].rect = Rect::new(snap(real.x + look.dx), snap(real.y + look.dy), real.w, real.h);
            let see = eu * look.alpha;
            let snapshot = if see < 1.0 && !rec { Some(c.pm.clone()) } else { None };
            // while a window is carried, a window whose drawing cannot have changed is put down again where it is now
            let px = |r: Rect| ((r.x * sc_).round() as i32, (r.y * sc_).round() as i32);
            let key = if rec && moving && !tw.animating() { self.drawing_key(i, hover_win == Some(i), look.lifted) } else { None };
            let kept = key.and_then(|k| self.win_cache.get(&wid).filter(|d| d.key == k && d.at.elapsed() < WIN_DRAWING_FOR));
            let mut first_layer = None;
            // GPU only: the chosen window effect, and a slight stretch while dragged
            let (anchor, sc) = {
                use glass_ui::anim::effect;
                let r = self.windows[i].rect;
                let centre = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                let (anchor, sc) = match win_fx {
                    effect::GENIE => (self.window_anchor(i), 0.1 + 0.9 * e.clamp(0.0, 1.06)),
                    effect::ZOOM => (centre, 0.86 + 0.14 * e.clamp(0.0, 1.06)),
                    effect::POP => (centre, 0.55 + 0.45 * e.clamp(0.0, 1.12)),
                    _ => (centre, 1.0),
                };
                (anchor, sc * look.scale)
            };
            if let Some(d) = kept {
                let ((x0, y0), (x1, y1)) = (d.at_px, px(self.windows[i].rect));
                c.push_moved(&d.layers, (x1 - x0, y1 - y0), see, sc, anchor);
                self.windows_reused += 1;
            } else if rec {
                let r = self.windows[i].rect;
                c.begin_layer(Rect::new(r.x - 3.0, r.y - 3.0 + (1.0 - e) * 14.0, r.w + 6.0, r.h + 6.0), see);
                first_layer = Some(c.layers.len());
                c.set_layer_transform(sc, anchor);
            }
            if kept.is_none() {
                if look.lifted > 0.01 {
                    c.soft_shadow(self.windows[i].rect, self.tokens.radius_window, 30.0 + 26.0 * look.lifted, 0.75 * look.lifted);
                }
                self.draw_window(c, i, is_top, e);
                c.end_layer();
                if let (Some(k), Some(from)) = (key, first_layer) {
                    let at_px = px(self.windows[i].rect);
                    self.win_cache.insert(wid, WinDrawing { key: k, at: std::time::Instant::now(), at_px, layers: c.copy_layers(from) });
                }
            }
            if let Some(snap) = snapshot {
                blend_back(c, &snap, self.windows[i].rect, see);
            }
            animating |= self.draw_electric(c, i);
            self.windows[i].rect = real;
            if is_top && self.ui.tab {
                let ids = self.ui.ids.clone();
                if !ids.is_empty() {
                    let pos = self.ui.focus.and_then(|f| ids.iter().position(|&x| x == f));
                    self.ui.focus = Some(ids[pos.map(|p| (p + 1) % ids.len()).unwrap_or(0)]);
                }
            }
            self.ui.mx = smx;
            self.ui.my = smy;
            self.ui.clicked = sclk;
        }
        self.windows.retain(|w| !(w.closing && w.open.x <= 0.004));

        // dock
        if fs.is_none() && !self.kiosk {
            self.draw_taskbar(c, dt_ms, instant);
            self.draw_panel(c);
        }
        if fs.is_none() && self.widgets.edit {
            self.ui.ids.clear();
            animating |= self.draw_widget_editor(c, dt_ms);
        }
        if fs.is_none() && self.draw_overview(c) {
            animating = true;
        }
        if fs.is_none() || !self.direct_ok {
            self.draw_popups(c);
            self.draw_override_redirect(c);
        }
        self.sync_x11_places();
        // launcher
        let lt = if self.launcher_open { 1.0 } else { 0.0 };
        let mut la = self.launcher_anim;
        la.target = lt;
        la.step(dt_ms, instant);
        self.launcher_anim = la;
        animating |= la.animating();
        if la.x > 0.002 {
            self.draw_launcher(c, la.unit());
        }
        self.qs_anim.target = if self.qs_open { 1.0 } else { 0.0 };
        self.qs_anim.step(dt_ms, instant);
        animating |= self.qs_anim.animating();
        if self.qs_open || (c.recording && self.qs_anim.x > 0.004) {
            let q = self.qs_rect();
            let tr = self.tray_rect();
            c.begin_layer(Rect::new(q.x - 4.0, q.y - 4.0, q.w + 8.0, q.h + 8.0), self.qs_anim.unit());
            c.set_layer_transform(glass_ui::anim::popup_scale(self.settings.anim_window, 0.9, self.qs_anim.x), (tr.x + tr.w / 2.0, tr.y + tr.h / 2.0));
            let (smx, smy, sclk) = (self.ui.mx, self.ui.my, self.ui.clicked);
            if !self.qs_open {
                self.ui.mx = -1000.0;
                self.ui.my = -1000.0;
                self.ui.clicked = false;
            }
            self.draw_quick_settings(c);
            self.ui.mx = smx;
            self.ui.my = smy;
            self.ui.clicked = sclk;
            c.end_layer();
        }
        if self.power_open {
            self.in_full_layer(c, Desktop::draw_power_popup);
        }
        self.update_edge_snap();
        if self.snap_preview.is_some() {
            self.draw_snap_preview(c);
            animating = true;
        }
        animating |= self.update_snap(dt_ms, instant);
        if self.snap_win.is_some() || (c.recording && self.snap_anim.x > 0.01) {
            self.draw_snap_flyout(c);
        }
        animating |= self.draw_ctx_menu(c, dt_ms, instant);
        animating |= self.draw_tray_popups(c, dt_ms);
        self.draw_bt_popup(c);
        // notification centre (calendar)
        if self.calendar_open {
            self.ui.ids.clear();
            self.draw_calendar(c);
            animating = true;
        }
        // the previews get the pointer back (it was hidden from everything underneath them)
        self.restore_peek_pointer(under_peek);
        let peeking = self.update_peek(dt_ms);
        let tip_active = self.update_tooltip(dt_ms);
        if tip_active && self.peek.open.is_none() {
            self.draw_tooltip(c);
            // frames are needed until it has appeared, not for as long as the pointer rests there
            animating |= self.tip.1 < 700.0;
        }
        self.draw_peek(c);
        animating |= peeking;
        self.draw_switcher(c);
        animating |= self.draw_osd(c, dt_ms);
        animating |= std::mem::take(&mut self.settings_busy);
        animating |= self.draw_desk_osd(c, dt_ms);
        self.restore_dialog_input(under_dialog);
        if self.polkit_dialog.is_none() {
            self.draw_bt_prompt(c);
            // one question at a time; not over a locked or fullscreen screen
            if self.bt_ui.prompts.is_empty() && !self.locked && fs.is_none() {
                self.draw_drive_prompt(c);
            }
        }
        if self.polkit_dialog.is_some() {
            c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
            self.draw_polkit(c, dt_ms);
            self.draw_frame_readout(c);
            c.end_layer();
        } else {
            self.draw_polkit(c, dt_ms);
            self.draw_frame_readout(c);
        }
        self.finish_dropdown(c, held);
        // dialogs over everything, each in a layer of its own: the GPU renderer shows only what is drawn into layers
        if self.crop_ui.is_some() {
            self.in_full_layer(c, Desktop::draw_cropper);
        }
        if self.snip.is_some() {
            self.in_full_layer(c, Desktop::draw_snip);
        }
        if self.add_ui.is_some() {
            self.in_full_layer(c, Desktop::draw_add_picker);
        }
        if self.font_ui.is_some() {
            self.in_full_layer(c, Desktop::draw_font_picker);
        }
        if self.shortcut_dialog.is_some() {
            self.in_full_layer(c, Desktop::draw_shortcut_dialog);
        }
        if self.emoji.is_some() {
            self.in_full_layer(c, Desktop::draw_emoji);
        }
        if self.spotlight.open.is_some() {
            self.in_full_layer(c, Desktop::draw_spotlight);
        }
        self.draw_share_indicator(c);
        if self.share_ask.is_some() {
            self.in_full_layer(c, Desktop::draw_share_question);
        }
        self.draw_lock_warning(c);
        self.draw_drag_badge(c);
        self.draw_dim(c);
        self.check_battery();
        // game mode: no pop-ups over a fullscreen window (they wait in the notification centre)
        if fs.is_none() && !self.kiosk {
            self.draw_toasts(c, instant);
        }
        animating |= !self.toasts.is_empty();
        for h in self.dock_hover.iter() {
            animating |= h.animating();
        }

        // persist settings once the pointer is released
        if self.settings_dirty && !self.ui.down {
            if self.settings.save().is_ok() {
                self.saves += 1;
            }
            self.settings_dirty = false;
        }
        self.ui.end_frame();
        animating
    }

    /// Regenerate the wallpaper when the size, mode, palette or wallpaper choice changed.
    fn ensure_wallpaper(&mut self) {
        let dark = self.tokens.dark;
        let style = if dark { self.settings.dark_style } else { self.settings.light_style };
        // while locked the wallpaper is blurred and dimmed as the lock screen wants it
        let fx = if self.locked { (true, (self.settings.lock_blur * 10.0) as u32, (self.settings.lock_dim * 100.0) as u32) } else { (false, 0, 0) };
        let key = (self.phys.0, self.phys.1, dark, style, self.shown_wallpaper().0, self.wallpaper_pic_key(), fx);
        if self.wallpaper.is_none() || key != self.wallpaper_key {
            self.wallpaper_key = key;
            let (w, h) = (key.0, key.1);
            // each screen gets the wallpaper fitted to itself
            let screens: Vec<(i32, i32, u32, u32)> = if self.screens.len() > 1 { self.screens.iter().map(|s| ((s.rect.x * self.scale).round() as i32, (s.rect.y * self.scale).round() as i32, (s.rect.w * self.scale).ceil() as u32, (s.rect.h * self.scale).ceil() as u32)).collect() } else { vec![(0, 0, w, h)] };
            let mut whole = Pixmap::new(w.max(1), h.max(1)).unwrap();
            for &(x, y, sw, sh) in &screens {
                let one = self.make_screen_wallpaper(sw.max(1), sh.max(1), dark, style);
                if screens.len() == 1 {
                    whole = one;
                } else {
                    whole.draw_pixmap(x, y, one.as_ref(), &PixmapPaint { blend_mode: tiny_skia::BlendMode::Source, ..Default::default() }, Transform::identity(), None);
                }
            }
            self.wallpaper_version += 1;
            self.wallpaper = Some(whole);
            if key.6 .0 {
                if let Some(base) = self.wallpaper.take() {
                    let mut pm = if key.6 .1 >= 10 { glass_ui::canvas::blur_pixmap(&base, key.6 .1 as f32 / 10.0 * self.scale) } else { base.clone() };
                    if key.6 .2 > 0 {
                        let mut p = Paint::default();
                        p.set_color_rgba8(0, 0, 0, (key.6 .2 as f32 * 2.55) as u8);
                        pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(), &p, Transform::identity(), None);
                    }
                    self.wallpaper = Some(pm);
                }
            }
        }
    }
    /// The chosen wallpaper at `w` x `h` pixels.
    fn make_screen_wallpaper(&mut self, w: u32, h: u32, dark: bool, style: usize) -> Pixmap {
        match self.shown_wallpaper().0 {
            1 => {
                let mut pm = make_wallpaper(w, h);
                if !dark {
                    // lighten the classic blobs for light mode
                    let mut p = Paint::default();
                    p.set_color_rgba8(255, 255, 255, 150);
                    pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, h as f32).unwrap(), &p, Transform::identity(), None);
                }
                pm
            }
            2 => glass_ui::wallpaper::solid(w, h, dark, style),
            3 => self.wallpaper_picture(w, h),
            _ => glass_ui::wallpaper::silk(w, h, dark, style),
        }
    }
    fn draw_wallpaper(&mut self, c: &mut Canvas) {
        self.ensure_wallpaper();
        if !c.recording {
            c.pm.draw_pixmap(0, 0, self.wallpaper.as_ref().unwrap().as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }
    /// The wallpaper image (the GPU renderer uploads it once).
    pub fn wallpaper_image(&mut self) -> &Pixmap {
        self.ensure_wallpaper();
        self.wallpaper.as_ref().unwrap()
    }
    /// The wallpaper with a number that changes whenever its pixels do.
    pub fn versioned_wallpaper(&mut self) -> (&Pixmap, u64) {
        self.ensure_wallpaper();
        (self.wallpaper.as_ref().unwrap(), self.wallpaper_version)
    }

    fn draw_launcher(&mut self, c: &mut Canvas, e: f32) {
        let t = self.tokens.clone();
        let snap = if e < 1.0 && !c.recording { Some(c.pm.clone()) } else { None };
        let mut r = self.launcher_rect();
        r.y += (1.0 - e) * 16.0;
        if c.recording {
            c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), e);
            let lr = self.launcher_rect();
            c.set_layer_transform(glass_ui::anim::popup_scale(self.settings.anim_window, 0.94, e), (lr.x + lr.w / 2.0, lr.y + lr.h / 2.0));
            c.dim(70);
        } else {
            c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, (70.0 * e) as u8]);
        }
        c.soft_shadow(r, 24.0, 28.0, 0.8);
        c.glass(r, t.rad(24.0), &t);
        // search field
        let sf = Rect::new(r.x + 24.0, r.y + 24.0, r.w - 48.0, 44.0);
        c.fill_rrect(sf, 12.0, t.wash(30));
        c.stroke_rrect(sf.inset(0.5), 12.0, 1.0, if self.query.is_empty() { t.wash(40) } else { t.accent });
        let mut query = std::mem::take(&mut self.query);
        let (down, x) = (self.ui.down, self.ui.mx);
        let caret = self.caret("launcher");
        if down {
            caret.drag(&query, x);
        } else {
            caret.release();
        }
        caret.draw(c, Rect::new(sf.x + 16.0, sf.y, sf.w - 32.0, sf.h), &query, &glass_ui::caret::Style::new(&t, 16.0, "Search applications"), true);
        self.query = std::mem::take(&mut query);
        let entries = self.launcher_entries();
        let vis = self.launcher_visible(entries.len());
        for (slot, idx) in vis.clone().enumerate() {
            let en = &entries[idx];
            let mut tile = self.launcher_tile(slot);
            tile.y -= (1.0 - e) * 16.0 * 0.0; // tiles ride with the panel; panel offset is applied via snapshot blend
            c.cursor_area(tile, "pointer");
            let hov = tile.contains(self.ui.mx, self.ui.my);
            if idx == self.launcher_sel {
                c.fill_rrect(tile, 14.0, [t.accent[0], t.accent[1], t.accent[2], 60]);
                c.stroke_rrect(tile.inset(0.5), 14.0, 1.5, [t.accent[0], t.accent[1], t.accent[2], 200]);
            } else if hov {
                c.fill_rrect(tile, 14.0, t.wash(30));
            }
            let ir = Rect::new(tile.x + 22.0, tile.y + 8.0, 64.0, 64.0);
            match &en.target {
                LaunchTarget::Builtin(_) => app_icon(c, ir, en.icon),
                LaunchTarget::Calc(_) | LaunchTarget::Url(_) => {
                    let (top, bot) = if matches!(en.target, LaunchTarget::Calc(_)) { ([255, 170, 90, 255], [235, 110, 60, 255]) } else { ([90, 190, 255, 255], [50, 110, 230, 255]) };
                    c.vgradient_rrect(ir, 16.0, top, bot);
                    c.stroke_rrect(ir.inset(0.5), 16.0, 1.0, t.wash(70));
                    if matches!(en.target, LaunchTarget::Calc(_)) {
                        c.fill_rrect(Rect::new(ir.x + 18.0, ir.y + 24.0, 28.0, 5.0), 2.5, [255, 255, 255, 240]);
                        c.fill_rrect(Rect::new(ir.x + 18.0, ir.y + 36.0, 28.0, 5.0), 2.5, [255, 255, 255, 240]);
                    } else {
                        c.stroke_rrect(Rect::new(ir.x + 16.0, ir.y + 16.0, 32.0, 32.0), 16.0, 2.5, [255, 255, 255, 240]);
                        c.line(ir.x + 16.0, ir.y + 32.0, ir.x + 48.0, ir.y + 32.0, 2.0, [255, 255, 255, 240]);
                        c.line(ir.x + 32.0, ir.y + 16.0, ir.x + 32.0, ir.y + 48.0, 2.0, [255, 255, 255, 240]);
                    }
                }
                LaunchTarget::Installed(_) if en.app.and_then(|i| self.installed_icon(i)).is_some() => {
                    let pm = en.app.and_then(|i| self.installed_icon(i)).unwrap();
                    glass_ui::icons::themed_icon(c, ir, &pm);
                }
                LaunchTarget::Installed(_) if en.app.and_then(|i| self.installed.get(i)).is_some_and(|a| glass_ui::icons::for_app(&a.id).is_some()) => app_icon(c, ir, en.app.and_then(|i| self.installed.get(i)).and_then(|a| glass_ui::icons::for_app(&a.id)).unwrap_or(Icon::Generic)),
                LaunchTarget::Installed(_) => {
                    // no icon found in the theme: a gradient tile with the app's initial
                    let hue = en.name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 6;
                    let (top, bot) = [
                        ([255, 140, 120, 255], [214, 70, 100, 255]),
                        ([150, 130, 255, 255], [90, 70, 200, 255]),
                        ([90, 210, 190, 255], [30, 140, 150, 255]),
                        ([255, 200, 100, 255], [230, 130, 50, 255]),
                        ([110, 190, 255, 255], [50, 110, 220, 255]),
                        ([170, 220, 120, 255], [90, 160, 80, 255]),
                    ][hue as usize];
                    c.vgradient_rrect(ir, 16.0, top, bot);
                    c.stroke_rrect(ir.inset(0.5), 16.0, 1.0, t.wash(70));
                    let letter: String = en.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                    let lw = c.text_width(&letter, 30.0, true);
                    c.text(ir.x + (ir.w - lw) / 2.0, ir.y + 44.0, &letter, 30.0, true, t.wash(240));
                }
            }
            // name, ellipsized to the tile
            let mut label = en.name.clone();
            let max_w = tile.w - 8.0;
            if c.text_width(&label, 13.0, true) > max_w {
                while label.pop().is_some() {
                    if c.text_width(&format!("{label}…"), 13.0, true) <= max_w {
                        break;
                    }
                }
                label.push('…');
            }
            let lw = c.text_width(&label, 13.0, true);
            c.text(tile.x + (tile.w - lw) / 2.0, tile.y + 90.0, &label, 13.0, true, t.text);
        }
        if entries.is_empty() {
            c.text(r.x + 32.0, r.y + 130.0, "No matching applications", 15.0, false, t.text_dim);
        }
        if entries.len() > LAUNCHER_COLS * LAUNCHER_ROWS {
            let total_rows = entries.len().div_ceil(LAUNCHER_COLS);
            let track = self.launcher_scrollbar();
            let last = (total_rows - LAUNCHER_ROWS).max(1);
            let th = (track.h * LAUNCHER_ROWS as f32 / total_rows as f32).max(28.0);
            // the bar can be pressed and dragged (a wider target than it looks)
            let grab = Rect::new(track.x - 8.0, track.y, track.w + 14.0, track.h);
            if self.launcher_bar_drag {
                let at = ((self.ui.my - track.y - th / 2.0) / (track.h - th).max(1.0)).clamp(0.0, 1.0);
                self.launcher_scroll_to((at * last as f32).round() as usize);
                self.launcher_bar_drag = self.ui.down;
            }
            let active = self.launcher_bar_drag || grab.contains(self.ui.mx, self.ui.my);
            let w = if active { 8.0 } else { 5.0 };
            c.fill_rrect(Rect::new(track.x + (track.w - w) / 2.0, track.y, w, track.h), w / 2.0, t.wash(30));
            let ty = track.y + (track.h - th) * self.launcher_row0.min(last) as f32 / last as f32;
            c.fill_rrect(Rect::new(track.x + (track.w - w) / 2.0, ty, w, th), w / 2.0, t.wash(if active { 180 } else { 120 }));
        }
        let hint = format!("{} application{}  ·  arrows to browse  ·  Enter to open  ·  Esc to close", entries.len(), if entries.len() == 1 { "" } else { "s" });
        c.text(r.x + 24.0, r.bottom() - 16.0, &hint, 12.0, false, t.text_dim);
        c.end_layer();
        if let Some(s) = snap {
            blend_back(c, &s, Rect::new(0.0, 0.0, self.w, self.h), e);
        }
    }

    /// Draw every window afresh in the next frame (tests compare kept drawings with fresh ones).
    pub fn forget_window_drawings(&mut self) {
        self.win_cache.clear();
    }
    /// Is a window being carried?
    pub fn moving_window(&self) -> bool {
        matches!(&self.drag, Some(d) if matches!(d.kind, DragKind::Move { .. }))
    }
    /// What window `i`'s drawing depends on apart from where it is, or None when it is not to be kept: the drawing is
    /// put down again while a window is carried (`WinDrawing`). The pointer moves with the carried window, so where it
    /// is inside that window stays the same (it is not looked at for that window). Windows showing pixels the desktop copies from an app are always drawn.
    fn drawing_key(&self, i: usize, hovered: bool, lifted: f32) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let w = &self.windows[i];
        if w.closing || w.minimized || self.ui.tab || self.ui.clicked {
            return None;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let AppKind::External(id) = w.app {
            let e = self.externals.get(&id)?;
            // drawn from the app's textures where the window is: always its latest frame
            let live = e.keyed.is_none() && e.popups.is_empty() && e.pm.as_ref().is_some_and(|p| p.pixmap().is_none());
            if !live {
                return None;
            }
            (e.csd, e.bscale.to_bits()).hash(&mut h);
        }
        let r = w.rect;
        (w.id, w.page, w.restore.is_some(), w.fs_restore.is_some(), w.dirty, w.caret, w.text.len()).hash(&mut h);
        (r.w.to_bits(), r.h.to_bits(), self.scale.to_bits(), Some(w.id) == self.windows.last().map(|t| t.id)).hash(&mut h);
        (self.window_title(i), self.ui.focus, (lifted * 32.0).round() as i32, self.tokens.dark, self.tokens.opaque).hash(&mut h);
        // (the carried window keeps the pointer where it was taken, give or take the rounding to whole pixels)
        let carried = self.drag.as_ref().is_some_and(|d| d.id == w.id);
        if hovered && !carried {
            ((self.ui.mx - r.x).round() as i32, (self.ui.my - r.y).round() as i32).hash(&mut h);
        }
        Some(h.finish())
    }
    fn draw_window(&mut self, c: &mut Canvas, i: usize, is_top: bool, e: f32) {
        let snapped = self.windows[i].restore.is_some() && self.windows[i].fs_restore.is_none();
        let t = self.tokens.clone();
        let mut r = self.windows[i].rect;
        r.y += (1.0 - e) * match self.settings.anim_window {
            glass_ui::anim::effect::FADE | glass_ui::anim::effect::NONE => 0.0,
            glass_ui::anim::effect::SLIDE => 72.0,
            _ => 14.0,
        };
        let app = self.windows[i].app;
        if let AppKind::External(id) = app {
            if self.externals.get(&id).is_some_and(|e| e.csd) && self.windows[i].fs_restore.is_none() {
                // the app draws its own frame: just a soft shadow and its pixels
                c.soft_shadow(r, 10.0, if is_top { 26.0 } else { 14.0 }, if is_top { 0.8 } else { 0.45 });
                if let Some(ext) = self.externals.get(&id) {
                    if let Some(pm) = ext.pm.as_ref() {
                        let (pm, k) = (pm.clone(), c.scale() / ext.bscale);
                        pm.draw(c, r.x, r.y, k, 0.0);
                    }
                }
                return;
            }
        }
        // maximized and split windows may be asked to have square corners
        let radius = if snapped && self.settings.win_square_snapped { 0.0 } else { t.radius_window };
        let sh = self.settings.win_shadow;
        if sh > 0.01 {
            c.soft_shadow(r, radius, (if is_top { 30.0 } else { 16.0 }) * (0.5 + sh / 2.0), (if is_top { 0.9 } else { 0.5 } * sh).min(1.0));
        }
        c.glass(r, radius, &t);
        if t.opaque {
            // solid mode: the title bar is its own tone so the window has structure
            c.push_clip_rounded(r, radius.min(r.h / 2.0));
            c.fill_rrect(Rect::new(r.x, r.y, r.w, title_h()), 0.0, t.opaque_card);
            c.pop_clip();
        }
        // titlebar
        let tc = if is_top { t.text } else { t.text_dim };
        let (tx0, tx1) = title_span(r);
        let icon_r = Rect::new(tx0 - 32.0, r.y + (title_h() - 22.0) / 2.0, 22.0, 22.0);
        self.draw_window_icon(c, icon_r, i);
        let title = self.window_title(i);
        let ts = self.settings.win_title_size;
        let title = c.ellipsize(&title, ts, true, tx1 - tx0);
        c.text(tx0, r.y + title_h() / 2.0 + ts * 0.37, &title, ts, true, tc);
        let maxed = self.windows[i].restore.is_some();
        let group_hover = [close_rect(r), minimize_rect(r), maximize_rect(r)].iter().any(|b| b.contains(self.ui.mx, self.ui.my));
        for (btn, kind) in [(close_rect(r), 2), (maximize_rect(r), 1), (minimize_rect(r), 0)] {
            c.cursor_area(btn, "pointer");
            let bh = btn.contains(self.ui.mx, self.ui.my);
            let (cx, cy) = (btn.x + btn.w / 2.0, btn.y + btn.h / 2.0);
            // every measure below is for a 24 px button
            let z = btn.w / 24.0;
            let ink = if buttons_left() { [60, 30, 20, 220] } else { t.text };
            if buttons_left() {
                // traffic lights: red / yellow / green dots, glyphs appear while the pointer is over the group
                let col = [[255, 95, 87, 255], [254, 188, 46, 255], [40, 200, 64, 255]][[1usize, 2, 0][kind]];
                let col = if is_top || group_hover { col } else { t.wash(70) };
                c.fill_circle(cx, cy, 6.8 * z, col);
                c.stroke_rrect(Rect::new(cx - 6.8 * z, cy - 6.8 * z, 13.6 * z, 13.6 * z), 6.8 * z, 0.8, [0, 0, 0, 40]);
                if !group_hover {
                    continue;
                }
            } else if kind == 2 {
                c.fill_circle(cx, cy, 10.0 * z, if bh { t.danger } else { t.wash(40) });
            } else {
                c.fill_circle(cx, cy, 10.0 * z, if bh { t.control_hover } else { t.wash(40) });
            }
            let k = if buttons_left() { 0.62 } else { 1.0 } * z;
            let gl = if kind == 2 && bh && !buttons_left() { [30, 10, 10, 255] } else { ink };
            match kind {
                2 => {
                    let d = 4.0 * k;
                    c.line(cx - d, cy - d, cx + d, cy + d, if buttons_left() { 1.3 } else { 1.8 }, gl);
                    c.line(cx + d, cy - d, cx - d, cy + d, if buttons_left() { 1.3 } else { 1.8 }, gl);
                }
                0 => {
                    let d = 5.0 * k;
                    let dy = if buttons_left() { 0.0 } else { 3.0 * z };
                    c.line(cx - d, cy + dy, cx + d, cy + dy, if buttons_left() { 1.4 } else { 1.8 }, gl);
                }
                _ if buttons_left() => {
                    // zoom: two small triangles pointing outwards (or inwards when maximized)
                    let (a, b2) = if maxed { (z, 3.2 * z) } else { (3.2 * z, z) };
                    let e = 1.5 * z;
                    c.fill_poly(&[(cx - a, cy + a), (cx - b2 - e, cy + b2 + e), (cx - b2 - e, cy + a), (cx - a, cy + a)], gl);
                    c.fill_poly(&[(cx + a, cy - a), (cx + b2 + e, cy - b2 - e), (cx + b2 + e, cy - a), (cx + a, cy - a)], gl);
                }
                _ if maxed => {
                    c.stroke_rrect(Rect::new(cx - 5.5 * z, cy - 2.5 * z, 8.0 * z, 8.0 * z), 1.5, 1.5, gl);
                    c.line(cx - 2.5 * z, cy - 4.5 * z, cx + 5.0 * z, cy - 4.5 * z, 1.5, gl);
                    c.line(cx + 5.0 * z, cy - 4.5 * z, cx + 5.0 * z, cy + 2.5 * z, 1.5, gl);
                }
                _ => c.stroke_rrect(Rect::new(cx - 5.0 * z, cy - 5.0 * z, 10.0 * z, 10.0 * z), 1.5, 1.6, gl),
            }
        }
        c.fill_rrect(Rect::new(r.x + 14.0, r.y + title_h() - 1.0, r.w - 28.0, 1.0), 0.0, t.wash(28));
        // content
        let content = content_rect(r);
        c.push_clip_rounded(r, radius.min(r.h / 2.0));
        c.push_clip(Rect::new(content.x, content.y, content.w, content.h - 4.0));
        let ownid = self.windows[i].id * 100;
        match app {
            AppKind::Settings => self.draw_settings(c, i, content, ownid),
            AppKind::Notes => self.draw_notes(c, i, content, ownid, is_top),
            AppKind::External(id) => self.draw_external(c, content, id),
            AppKind::Tasks => self.draw_tasks(c, i, content, ownid, is_top),
            AppKind::Clipboard => self.draw_clipboard(c, content),
        }
        c.pop_clip();
        c.pop_clip();
        // resize grip (not while maximized)
        let g = grip_rect(r);
        for k in 0..(if self.windows[i].restore.is_some() { 0 } else { 3 }) {
            let o = 6.0 + k as f32 * 5.0;
            c.line(g.right() - o, g.bottom() - 6.0, g.right() - 6.0, g.bottom() - o, 1.4, t.wash(110));
        }
    }

    /// A small stack of sheets beside the pointer while files are dragged between windows.
    fn draw_drag_badge(&mut self, c: &mut Canvas) {
        if !self.dragging_files || self.locked {
            return;
        }
        // above the pointer: applications put their own "drop here" hint below it
        let r = Rect::new(self.ui.mx + 12.0, self.ui.my - 40.0, 26.0, 30.0);
        let accent = self.tokens.accent;
        c.begin_layer(Rect::new(r.x - 8.0, r.y - 8.0, r.w + 22.0, r.h + 22.0), 1.0);
        c.fill_rrect(Rect::new(r.x + 5.0, r.y + 5.0, r.w, r.h), 5.0, [accent[0], accent[1], accent[2], 150]);
        c.fill_rrect(r, 5.0, [accent[0], accent[1], accent[2], 245]);
        for k in 0..3 {
            c.fill_rrect(Rect::new(r.x + 6.0, r.y + 9.0 + k as f32 * 6.0, 14.0, 2.0), 1.0, [255, 255, 255, 235]);
        }
        c.end_layer();
        self.settings_busy = true;
    }
    /// Draw something that may cover the whole screen in its own layer.
    fn in_full_layer(&mut self, c: &mut Canvas, draw: fn(&mut Desktop, &mut Canvas)) {
        c.begin_layer(Rect::new(0.0, 0.0, self.w, self.h), 1.0);
        draw(self, c);
        c.end_layer();
    }
    fn draw_notes(&mut self, c: &mut Canvas, i: usize, content: Rect, base: u32, is_top: bool) {
        let t = self.tokens.clone();
        let pad = Rect::new(content.x + 20.0, content.y + 12.0, content.w - 40.0, content.h - 76.0);
        if t.opaque {
            c.fill_rrect(pad, 12.0, t.opaque_field);
            c.stroke_rrect(pad.inset(0.5), 12.0, 1.0, t.opaque_edge);
        } else {
            // a field: dark glass gets a darker well, light glass a brighter one (not a gray smudge)
            c.fill_rrect(pad, 12.0, if t.dark { [0, 0, 0, 46] } else { [255, 255, 255, 120] });
            c.stroke_rrect(pad.inset(0.5), 12.0, 1.0, t.wash(30));
        }
        // a press in the text gives it the keyboard back, and puts the cursor there (found while it is laid out)
        let clicked = self.ui.clicked && pad.contains(self.ui.mx, self.ui.my);
        if clicked {
            self.ui.focus = None;
        }
        // editing goes to the text area when this window is on top and no button has focus
        if is_top && self.ui.focus.is_none() {
            use glass_ui::edit::Key as K;
            use glass_ui::ui::TextEdit;
            let edits = std::mem::take(&mut self.ui.edits);
            if edits.iter().any(|e| matches!(e, TextEdit::Key(K::Char('v'), m) if m.ctrl)) {
                self.events.push(ShellEvent::Paste);
            }
            let w = &mut self.windows[i];
            for e in edits {
                let len = w.text.chars().count();
                match e {
                    TextEdit::Type(typed) => {
                        for ch in typed.chars().filter(|&ch| ch == '\n' || !ch.is_control()) {
                            let b = byte_at(&w.text, w.caret);
                            w.text.insert(b, ch);
                            w.caret += 1;
                            w.dirty = true;
                        }
                    }
                    TextEdit::Key(K::Backspace, _) if w.caret > 0 => {
                        let b = byte_at(&w.text, w.caret - 1);
                        w.text.remove(b);
                        w.caret -= 1;
                        w.dirty = true;
                    }
                    TextEdit::Key(K::Delete, _) if w.caret < len => {
                        let b = byte_at(&w.text, w.caret);
                        w.text.remove(b);
                        w.dirty = true;
                    }
                    TextEdit::Key(K::Left, _) => w.caret = w.caret.saturating_sub(1),
                    TextEdit::Key(K::Right, _) => w.caret = (w.caret + 1).min(len),
                    TextEdit::Key(key @ (K::Home | K::End), _) => {
                        let chars: Vec<char> = w.text.chars().collect();
                        if key == K::Home {
                            while w.caret > 0 && chars[w.caret - 1] != '\n' {
                                w.caret -= 1;
                            }
                        } else {
                            while w.caret < len && chars[w.caret] != '\n' {
                                w.caret += 1;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let text = self.windows[i].text.clone();
        let caret = self.windows[i].caret;
        c.push_clip(pad.inset(2.0));
        let (mut x, mut y) = (pad.x + 14.0, pad.y + 30.0);
        let maxx = pad.right() - 14.0;
        let mut caret_xy: Option<(f32, f32)> = None;
        if text.is_empty() {
            c.text(x, y, "Start typing…", 16.0, false, t.text_dim);
            caret_xy = Some((x, y));
        }
        let mut idx = 0usize; // char index of the start of the current word
        // the place nearest the press: first by line, then along it
        let aim = clicked.then_some((self.ui.mx, self.ui.my + 5.0));
        let mut nearest: Option<(f32, f32, usize)> = None;
        let mut near = |x: f32, y: f32, at: usize| {
            if let Some((px, py)) = aim {
                let d = (((y - py).abs() / 24.0).round(), (x - px).abs(), at);
                if nearest.is_none_or(|n| (d.0, d.1) < (n.0, n.1)) {
                    nearest = Some(d);
                }
            }
        };
        near(x, y, 0);
        for line_part in text.split('\n') {
            near(pad.x + 14.0, y, idx);
            for word in line_part.split_inclusive(' ') {
                let wlen = word.chars().count();
                let w = c.text_width(word, 16.0, false);
                if x + w > maxx && x > pad.x + 14.0 {
                    x = pad.x + 14.0;
                    y += 24.0;
                }
                if caret_xy.is_none() && caret >= idx && caret <= idx + wlen {
                    let prefix: String = word.chars().take(caret - idx).collect();
                    caret_xy = Some((x + c.text_width(&prefix, 16.0, false), y));
                }
                if aim.is_some() {
                    for (n, (b, ch)) in word.char_indices().enumerate() {
                        let edge = x + c.text_width(&word[..b + ch.len_utf8()], 16.0, false);
                        near(edge, y, idx + n + 1);
                    }
                }
                x += c.text(x, y, word, 16.0, false, t.text);
                idx += wlen;
            }
            if line_part.is_empty() && caret_xy.is_none() && caret == idx {
                caret_xy = Some((pad.x + 14.0, y));
            }
            x = pad.x + 14.0;
            y += 24.0;
            idx += 1; // the newline
        }
        if let Some((_, _, at)) = nearest {
            self.windows[i].caret = at;
            self.settings_busy = true;
        }
        if let (true, Some((cx, cy))) = (is_top, caret_xy) {
            c.fill_rrect(Rect::new(cx, cy - 15.0, 2.0, 20.0), 1.0, t.accent);
        }
        c.pop_clip();
        let words = text.split_whitespace().count();
        let by = pad.bottom() + 14.0;
        c.text(pad.x, by + 17.0, &format!("{} words · {} characters", words, text.chars().count()), 12.0, false, t.text_dim);
        let br = Rect::new(pad.right() - 80.0, by, 80.0, 28.0);
        if self.ui.button(c, &t, base + 1, br, "Clear", false) {
            let w = &mut self.windows[i];
            if !w.text.is_empty() {
                w.dirty = true;
            }
            w.text.clear();
            w.caret = 0;
        }
        let sr = Rect::new(br.x - 88.0, by, 80.0, 28.0);
        if self.ui.button(c, &t, base + 2, sr, "Save", self.windows[i].dirty) {
            let _ = self.save_notes(i);
        }
    }

}


/// Fade the freshly drawn region from `snap` (state before drawing) toward the result by `e`.
fn blend_back(c: &mut Canvas, snap: &Pixmap, r: Rect, e: f32) {
    let w = c.pm.width() as i32;
    let h = c.pm.height() as i32;
    let m = 50.0;
    let (x0, y0) = (((r.x - m).max(0.0)) as i32, ((r.y - m).max(0.0)) as i32);
    let (x1, y1) = (((r.right() + m + 20.0).min(w as f32)) as i32, ((r.bottom() + m + 20.0).min(h as f32)) as i32);
    let k = (e * 256.0) as u32;
    let data = c.pm.data_mut();
    let sd = snap.data();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            for ch in 0..4 {
                let a = sd[i + ch] as u32;
                let b = data[i + ch] as u32;
                data[i + ch] = ((a * (256 - k) + b * k) >> 8) as u8;
            }
        }
    }
}

/// Make every pixel of the glass key colour transparent (premultiplied RGBA).
fn key_out(pm: &Pixmap) -> Pixmap {
    let mut out = pm.clone();
    for px in out.data_mut().chunks_exact_mut(4) {
        if px[3] == 255 && (px[0] as i32 - GLASS_KEY[0] as i32).abs() <= 1 && (px[1] as i32 - GLASS_KEY[1] as i32).abs() <= 1 && (px[2] as i32 - GLASS_KEY[2] as i32).abs() <= 1 {
            px.copy_from_slice(&[0, 0, 0, 0]);
        }
    }
    out
}

/// ~/Pictures (or $XDG_PICTURES_DIR): where screenshots go.
pub fn pictures_dir() -> std::path::PathBuf {
    std::env::var("XDG_PICTURES_DIR").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join("Pictures"))
}

pub fn make_wallpaper(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let (wf, hf) = (w as f32, h as f32);
    let mut p = Paint::default();
    p.shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(wf, hf),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(22, 28, 84, 255)),
            GradientStop::new(0.5, Color::from_rgba8(56, 40, 128, 255)),
            GradientStop::new(1.0, Color::from_rgba8(14, 96, 124, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
    let blobs = [
        (0.2, 0.25, 0.38, (255, 110, 170)),
        (0.78, 0.2, 0.34, (80, 200, 255)),
        (0.55, 0.85, 0.42, (255, 180, 90)),
        (0.1, 0.9, 0.3, (120, 90, 255)),
    ];
    for (bx, by, br, (r, g, b)) in blobs {
        let (cx, cy, rad) = (bx * wf, by * hf, br * wf.min(hf * 1.6));
        let sh = RadialGradient::new(
            Point::from_xy(cx, cy),
            0.0,
            Point::from_xy(cx, cy),
            rad,
            vec![GradientStop::new(0.0, Color::from_rgba8(r, g, b, 200)), GradientStop::new(1.0, Color::from_rgba8(r, g, b, 0))],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(sh) = sh {
            let mut p = Paint::default();
            p.shader = sh;
            pm.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &p, Transform::identity(), None);
        }
    }
    let _ = lerp(0.0, 1.0, 0.5);
    pm
}
