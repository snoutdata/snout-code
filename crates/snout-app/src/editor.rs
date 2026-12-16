//! Files open in GPUI Kit's `Editor` as center tabs, highlighted with tree-sitter: Java,
//! Kotlin and YAML from GPUI Kit, Groovy (Gradle scripts) and Java properties registered
//! here. The status bar's breadcrumbs show where the file sits in the repository. ⌘S saves.
//! A tab remembers its file, so the dock layout brings it back. A tab opened by a single
//! click in the file tree is a preview: the next preview takes its place until it is
//! edited or double-clicked.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    actions, div, px,
};
use gpui::{Bounds, Hsla, Pixels, canvas, point, size};
use gpui_component::dock::{PanelInfo, PanelState};
use gpui_component::input::{
    Editor, EditorState, InputEvent, InputState, Position, RangeDecoration, RangeDecorationCollection,
    RangeDecorationStyle, RopeExt as _, TabSize,
};
use snout_core::gutter::{LineChange, LineChangeKind};

use crate::dialogs::SaveAnswer;
use crate::editing::{self, Edit};
use crate::lang::providers::DocLink;

pub mod blame;
mod claude;
pub mod context_actions;
mod impl_gutter;
mod inlay;
mod landing;
mod lang_features;
pub mod markdown_preview;
pub mod navigation;
pub mod pom_lang;
pub mod problem_hover;
pub mod recording;
mod refactor;
mod run_gutter;
pub mod settings_lang;
mod spring_gutter;
use crate::look;
use crate::theme::{mix, palette};
pub use blame::{GitRequest, Row};
pub use claude::{
    AgentCard, Answer, ClaudeRequest, LIVE_TICK, LaneRun, Outcome, Presence, Proposal, Review, STREAM_TICK, Writer,
};
pub use impl_gutter::{Overridable, impl_marks_of, overridables};
pub use inlay::{ParamHint, argument_at, hint_label, is_param_hint};
pub use lang_features::{class_file_name, is_class_file_path};
pub use markdown_preview::{MdView, is_markdown};
pub use problem_hover::{Bulb, CannedLang, Fixes, HoverCard, Spot};
pub use refactor::{Refactoring, new_name};
pub use run_gutter::{CODE_PAD, GutterMenu, Lanes, PLAIN_PAD, runnables_of};
pub use spring_gutter::{SpringItem, spring_items, spring_of};

actions!(
    editor,
    [
        Save,
        ToggleComment,
        DuplicateLine,
        MoveLineUp,
        MoveLineDown,
        ToggleSoftWrap,
        FindReferences,
        RenameSymbol,
        FormatDocument,
        OrganizeImports,
        ShowSignature,
        CancelRename,
        AcceptChanges,
        RejectChanges,
        SendToClaude,
        ExtractMethod,
        ExtractVariable,
        ExtractConstant,
        ExtractField,
        Inline,
        FormatSelection,
        ShowContextActions,
        TabAcceptsCompletion,
        ApplyTopFix,
        AnnotateWithGitBlame,
        GoToDeclaration,
        GoToImplementations,
        ToggleMarkdownPreview,
    ]
);

/// The gutter's menu: the condition of the breakpoint on this line (from 0).
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = editor, no_json)]
pub struct BreakpointConditionAt(pub u32);

/// The editors' font size, which ⌘+ and ⌘- change for every tab.
pub struct EditorFont(pub f32);

impl Global for EditorFont {}

pub const FONT_MIN: f32 = 8.;
pub const FONT_MAX: f32 = 32.;

/// What new editor tabs start with, from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorDefaults {
    /// The indentation of a file whose text shows none.
    pub tab_size: usize,
    pub soft_wrap: bool,
    pub show_whitespace: bool,
    /// Java editors show the names of the parameters literal arguments are passed to.
    pub param_hints: bool,
    /// When the hover card shows, and after how long a rest.
    pub show_hover: crate::settings::ShowHover,
    pub hover_delay: Duration,
    /// Who wrote each class and method, after its line.
    pub author_hints: bool,
    /// The caret line's blame after its end.
    pub line_blame: bool,
    /// The key held to click through to a declaration.
    pub nav_modifier: crate::settings::NavModifier,
}

impl Global for EditorDefaults {}

impl EditorDefaults {
    pub fn of(s: &crate::settings::Settings) -> Self {
        Self {
            tab_size: s.tab_size.clamp(1, 8),
            soft_wrap: s.soft_wrap,
            show_whitespace: s.show_whitespace,
            param_hints: s.param_hints,
            show_hover: s.show_hover,
            hover_delay: Duration::from_millis(s.hover_delay_ms.min(crate::settings::HOVER_DELAY_MAX)),
            author_hints: s.blame_author_hints,
            line_blame: s.blame_current_line,
            nav_modifier: s.click_nav_modifier,
        }
    }

    pub fn now(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or(Self {
            tab_size: 4,
            soft_wrap: false,
            show_whitespace: false,
            param_hints: true,
            show_hover: Default::default(),
            hover_delay: Duration::from_millis(crate::settings::HOVER_DELAY_MS),
            author_hints: true,
            line_blame: false,
            nav_modifier: Default::default(),
        })
    }
}

/// The editors' font size now.
pub fn font_size(cx: &App) -> f32 {
    cx.try_global::<EditorFont>().map_or(look::MONO_SIZE, |f| f.0)
}

/// How often an open file is checked for changes made elsewhere.
pub const DISK_POLL: Duration = Duration::from_millis(700);

/// How far bracket matching looks from the caret.
const BRACKET_REACH: usize = 16 * 1024;

/// The name an editor tab goes by in a saved layout.
pub const PANEL_NAME: &str = "Editor";

/// Register the grammars GPUI Kit does not carry.
pub fn register_languages() {
    use gpui_component::highlighter::{LanguageConfig, LanguageRegistry};
    let registry = LanguageRegistry::singleton();
    let groovy = tree_sitter::Language::new(dekobon_tree_sitter_groovy::LANGUAGE);
    registry.register(
        "groovy",
        &LanguageConfig::new("groovy", groovy, vec![], dekobon_tree_sitter_groovy::HIGHLIGHTS_QUERY, "", ""),
    );
    let properties = tree_sitter::Language::new(tree_sitter_properties::LANGUAGE);
    registry.register(
        "properties",
        &LanguageConfig::new("properties", properties, vec![], tree_sitter_properties::HIGHLIGHTS_QUERY, "", ""),
    );
    let scala = tree_sitter::Language::new(tree_sitter_scala::LANGUAGE);
    let highlights = scala_highlights();
    registry.register("scala", &LanguageConfig::new("scala", scala, vec![], &highlights, "", ""));
}

/// The Scala grammar's highlights, its captures named as the theme names them: the grammar
/// writes Neovim's older names (`@conditional`, `@method`, `@parameter`), which the theme
/// does not color.
fn scala_highlights() -> String {
    const NAMES: &[(&str, &str)] = &[
        ("@conditional", "@keyword"),
        ("@repeat", "@keyword"),
        ("@include", "@keyword"),
        ("@exception", "@keyword"),
        ("@storageclass", "@keyword"),
        ("@type.qualifier", "@keyword"),
        ("@method.call", "@function"),
        ("@method", "@function"),
        ("@parameter", "@variable"),
        ("@float", "@number"),
        ("@namespace", "@variable"),
    ];
    let mut q = tree_sitter_scala::HIGHLIGHTS_QUERY.to_owned();
    for (from, to) in NAMES {
        q = q.replace(from, to);
    }
    q
}

/// The highlighter for `path`, by its name.
pub fn language_for(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "scala" | "sc" | "sbt" => "scala",
        "groovy" | "gradle" | "gvy" => "groovy",
        "yml" | "yaml" => "yaml",
        "properties" => "properties",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "json" | "jsonc" => "json",
        // SCSS and Less read well enough with the CSS grammar: rules, properties, values.
        "css" | "scss" | "less" => "css",
        // A POM and other XML: the HTML grammar reads its tags, attributes and comments.
        "xml" | "pom" | "xsd" | "html" | "htm" => "html",
        // A class file of a library, shown as the source the server gives.
        "class" => "java",
        _ if name == "Jenkinsfile" => "groovy",
        _ => "text",
    }
}

/// How a file is laid out: its indentation and line endings, read when it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileInfo {
    /// Indented with tabs rather than spaces.
    pub tabs: bool,
    /// Columns per indentation level.
    pub width: usize,
    pub crlf: bool,
}

impl FileInfo {
    /// Guess from the text: the step most lines indent by, and the line ending it uses.
    pub fn detect(text: &str) -> Self {
        Self::detect_or(text, 4)
    }

    /// As [`Self::detect`], with `width` for a text that shows no indentation.
    pub fn detect_or(text: &str, width: usize) -> Self {
        let mut tab_lines = 0;
        let mut space_lines = 0;
        let mut steps = [0usize; 9];
        let mut last = 0usize;
        for line in text.lines().take(5000) {
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('\t') {
                tab_lines += 1;
                continue;
            }
            let indent = line.len() - line.trim_start_matches(' ').len();
            if indent > 0 {
                space_lines += 1;
            }
            let step = indent.abs_diff(last);
            if (2..=8).contains(&step) {
                steps[step] += 1;
            }
            last = indent;
        }
        let width =
            [4, 2, 8, 3].into_iter().max_by_key(|&w| (steps[w], w == 4)).filter(|&w| steps[w] > 0).unwrap_or(width);
        Self { tabs: tab_lines > space_lines, width, crlf: text.contains("\r\n") }
    }

    /// What the status bar says about the indentation.
    pub fn indent_label(&self) -> String {
        if self.tabs {
            t!("editor-tab", width = (self.width).to_string())
        } else {
            t!("editor-spaces", width = (self.width).to_string())
        }
    }
}

/// What an editor tab tells the workspace.
pub enum EditorEvent {
    /// It has the keyboard.
    Focused,
    /// Its text changed.
    Changed,
    /// It wrote its text to the file.
    Saved,
    /// It took the file's new text from disk; this was the text before.
    Reloaded(String),
    /// A new file Claude proposed was rejected: the tab has nothing left to show.
    Discarded,
    /// The caret moved (the session remembers where it is).
    CaretMoved,
    /// Something to do with Claude Code's changes (a key, a button of the tab's bar).
    Claude(ClaudeRequest),
    /// Who wrote which lines moved with the text typed here ([`EditorPanel::agent_lines`]).
    AgentLines,
    /// Something for the Git view (the annotation column's commit).
    Git(GitRequest),
    /// A jump within the file left the caret's place (Navigate ▸ Back comes back to it).
    Jumped(Position),
}

pub struct EditorPanel {
    pub path: PathBuf,
    pub state: Entity<EditorState>,
    /// The text as it is on disk.
    saved: String,
    pub dirty: bool,
    /// The tab a single click opened; the next preview replaces it.
    pub preview: bool,
    pub info: FileInfo,
    /// The repository the file is in, for the breadcrumbs.
    root: Option<PathBuf>,
    error: Option<String>,
    /// Lines wrap at the window edge.
    pub soft_wrap: bool,
    /// The file changed on disk while the tab had changes of its own.
    pub conflict: bool,
    /// The file was deleted on disk (in Finder, by Git, by a tool) while its tab was open: the
    /// tab keeps its text, unsaved, and saving writes the file again.
    pub deleted: bool,
    /// A new file not saved yet (⌘N), by its number: Untitled-N. It has no path; saving
    /// asks where to put it.
    pub untitled: Option<usize>,
    /// The file's modification time and length when last read or written.
    disk: Option<(SystemTime, u64)>,
    /// The frames around the bracket at the caret and its match.
    brackets: Option<RangeDecorationCollection>,
    pub bracket_pair: Option<(usize, usize)>,
    /// What the brackets were found for: the caret and the text's revision.
    seen: (usize, u64),
    revision: u64,
    /// The file as the last commit has it (none for a file Git does not track).
    head: Option<Arc<String>>,
    /// The lines added, changed and removed since the last commit, for the gutter.
    pub changes: Arc<Vec<LineChange>>,
    /// The gutter marks drawn on the last frame, in window coordinates.
    pub painted: Rc<RefCell<Vec<GutterMark>>>,
    /// The document as its language server knows it (a Java file of a Gradle build).
    pub lang: Option<Rc<DocLink>>,
    /// A settings file (the user's, or a project's): completed and checked from its schema.
    pub settings_file: Option<crate::settings_json::Which>,
    /// What the server reports about the file, as it sent it.
    pub problems: Vec<lsp_types::Diagnostic>,
    /// The hover card, the gutter's bulb and the context actions.
    pub hover: problem_hover::HoverState,
    /// The call whose arguments are being typed, and the task asking about it.
    pub signature: Option<lsp_types::SignatureHelp>,
    _signature: Option<Task<()>>,
    /// The line signature help was asked on.
    signature_line: Option<u32>,
    /// The new name being typed for the symbol at the caret (F2).
    pub rename: Option<Entity<InputState>>,
    /// The ways a refactoring can go, while the menu at the caret asks which.
    pub choices: Option<refactor::Choices>,
    /// The right click's menu, while it is open.
    pub context: crate::components::MenuOverlay,
    /// A note at the caret: why a command did nothing.
    pub hint: Option<String>,
    _hint: Option<Task<()>>,
    _refactor: Option<Task<()>>,
    /// Prettier reformatting the file.
    _format: Option<Task<()>>,
    /// A class file of a library (`jdt://`), shown read only.
    pub class_file: Option<(lsp_types::Uri, PathBuf)>,
    /// A change Claude proposes, under review, and the ones waiting after it.
    pub review: Option<Review>,
    pub queue: VecDeque<Proposal>,
    /// Who wrote which lines this session (the ledger's record of this file, carried along as
    /// the text changes here), and the ledger's edits it points into.
    pub agent_lines: Option<crate::claude_ide::ledger::Owners>,
    /// The ledger's record of this file the tab last took (its lines).
    pub agent_seen: Option<Arc<Vec<Option<u32>>>>,
    pub agent_edits: Arc<Vec<crate::claude_ide::ledger::EditRecord>>,
    /// The agents' lane in the gutter as drawn last: each run's lines, its edit, where.
    agent_painted: Rc<RefCell<Vec<claude::LanePainted>>>,
    /// The card of an agent's mark under the pointer, and whether the pointer is on it.
    pub agent_card: Option<claude::AgentCard>,
    card_hovered: bool,
    /// The agent card's pending hide, so the pointer can cross the gap to the card.
    _agent_card_hide: Option<Task<()>>,
    /// Annotate with Git Blame (and with Agents): the column of who changed each line, the
    /// author hints and the caret line's blame.
    pub blame: blame::BlameView,
    /// Click navigation: the link under the pointer, the usages or implementations popup.
    pub nav: navigation::NavState,
    /// An agent changed the file while the editor did not follow: a dot on the tab.
    pub touched: bool,
    /// Pinned to the front of the tab bar: the bulk closes (others, left, right) pass it by.
    pub pinned: bool,
    /// The agent behind the changes waiting for review here, for their colour.
    pub claude_agent: Option<crate::agents::Agent>,
    /// The agent writing here (or that just stopped): its caret and flag.
    pub presence: Option<claude::Presence>,
    /// Lines an agent wrote, fading from its colour: the line, when, the colour.
    pub fades: Vec<(usize, Instant, Hsla)>,
    _fade_task: Option<Task<()>>,
    /// Where the agent's caret was drawn, gliding.
    glide: Rc<RefCell<claude::Glide>>,
    /// Lines of a followed change, fading.
    pub flash: Option<claude::Flash>,
    /// An edit Claude made on its own, playing out: struck, typed in, lit.
    pub live: Option<claude::Live>,
    _live_task: Option<Task<()>>,
    /// Claude is about to change the file: the disk check waits for its report.
    pub claude_hold: Option<Instant>,
    /// The file before Claude's unreviewed changes (empty for a file Claude made), and
    /// the hunks from it to the text, for the gutter's Claude marks.
    pub claude_base: Option<Arc<String>>,
    pub claude_hunks: Arc<Vec<crate::claude_ide::review::Hunk>>,
    /// Claude's changes shown inline, the bar above them.
    pub claude_diff: bool,
    /// When the user last typed here, and how many changes the app made that the editor
    /// has yet to report (they are not the user's typing).
    pub edited_at: Option<Instant>,
    writing: u32,
    _review_task: Option<Task<()>>,
    _flash_task: Option<Task<()>>,
    _diff: Option<Task<()>>,
    /// What the file holds to run (test classes and methods, main classes), for the gutter.
    pub runnables: Option<Rc<crate::run::FileRunnables>>,
    _runnables: Option<Task<()>>,
    /// The gutter's menu, while it shows.
    pub gutter_menu: Option<GutterMenu>,
    /// A recording writes here, or picked locators come here: the bar above the text.
    pub recording: Option<recording::RecordBar>,
    /// Where the gutter's lanes were drawn last.
    pub lanes: run_gutter::LanesCell,
    /// The padding left of the line numbers, for the gutter's lanes.
    pub gutter_pad: f32,
    /// The file's Spring marks (beans, injection points, endpoints), by line.
    pub spring: Option<Rc<crate::spring::FileSpring>>,
    /// The Spring model's revision the marks were asked for under.
    spring_seen: u64,
    _spring: Option<Task<()>>,
    _spring_settle: Option<Task<()>>,
    /// The declarations something implements, for the gutter.
    pub impls: impl_gutter::ImplMarks,
    /// What a Markdown tab shows: the text, the preview, or both.
    pub md_view: MdView,
    /// The text the preview renders.
    md_text: SharedString,
    /// The resolved values of `@Value` placeholders, by line.
    pub hints: Rc<Vec<(u32, String)>>,
    _hints: Option<Task<()>>,
    /// The names of the parameters literal arguments are passed to, where the arguments
    /// start.
    pub param_hints: Rc<Vec<ParamHint>>,
    _param_hints: Option<Task<()>>,
    _param_settle: Option<Task<()>>,
    /// How many times in a row the engine could not answer for the hints yet.
    param_tries: u32,
    /// The text the hints' places count in.
    param_text: gpui_component::input::Rope,
    /// The Spring mark under the pointer: its line, where the pointer is, and what it says.
    pub gutter_tip: Option<(u32, gpui::Point<Pixels>, String)>,
    /// Where the caret was when last looked at, to tell when it moves.
    caret_seen: usize,
    /// How far down a restored tab's view was, until it has been laid out to scroll there.
    pending_scroll: Option<f32>,
    /// Where the last jump landed: the view scrolling there, the word lit up.
    landing: landing::Landing,
    /// The file is being read from the host; the tab shows it once it is.
    pub loading: bool,
    /// What was asked of the tab while its file was being read, done once it is: where
    /// to put the caret (and whether to take the keyboard), and text to take from a split.
    pending_caret: Option<(Position, bool)>,
    pending_sync: Option<String>,
    /// What waits for the file to be read.
    #[allow(clippy::type_complexity)]
    after_load: Vec<Box<dyn FnOnce(&mut Self, &mut Window, &mut Context<Self>)>>,
    /// The Gradle build the file belongs to, as the host showed it when the file was read.
    pub(crate) build_root: Option<PathBuf>,
    /// The Angular workspace a TypeScript or HTML file lies in, found when it was read.
    pub(crate) angular_root: Option<PathBuf>,
    /// The file was there when last read (a new file Claude proposes is not).
    on_disk: bool,
    /// A look at the file on the host is under way.
    checking: bool,
    /// A tab a saved session brought back: it closes when its file has gone.
    pub close_if_gone: bool,
    _load: Option<Task<()>>,
    focus: FocusHandle,
    _poll: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for EditorPanel {}

impl EditorPanel {
    /// Open `path` in a new editor.
    pub fn open(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = EditorDefaults::now(cx);
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(defaults.soft_wrap)
                .show_whitespaces(defaults.show_whitespace)
        });
        let subscriptions = vec![
            cx.subscribe(&state, |this, state, e: &InputEvent, cx| match e {
                InputEvent::Change => {
                    this.revision += 1;
                    this.hide_card(cx);
                    this.blame_text_changed(cx);
                    this.nav.link = None;
                    this.param_hints_changed(cx);
                    this.lang_changed(cx);
                    this.check_settings_text(cx);
                    this.spring_changed(cx);
                    this.impls_changed(cx);
                    if this.writing > 0 {
                        this.writing -= 1;
                    } else {
                        this.edited_at = Some(Instant::now());
                    }
                    // A live edit decides at its end whether the tab differs from the file.
                    if this.live.is_none() {
                        // Compared in place: no copy of a large file on every keystroke.
                        let text = state.read(cx).text();
                        let dirty = this.deleted || text.len() != this.saved.len() || *text != this.saved.as_str();
                        if dirty {
                            // Editing keeps a preview tab.
                            this.preview = false;
                        }
                        if dirty != this.dirty {
                            this.dirty = dirty;
                        }
                    }
                    this.diff_soon(cx);
                    this.review_changed(cx);
                    cx.emit(EditorEvent::Changed);
                    cx.notify();
                }
                InputEvent::Focus => {
                    if this.touched {
                        this.touched = false;
                        cx.notify();
                    }
                    cx.emit(EditorEvent::Focused)
                }
                _ => {}
            }),
            // The caret moved or the text changed: find the brackets again, and let the
            // signature help go once the caret leaves its line.
            cx.observe(&state, |this, state, cx| {
                this.match_brackets(cx);
                this.follow_signature(cx);
                this.bulb_soon(cx);
                this.card_follow_scroll(cx);
                let caret = state.read(cx).cursor();
                if caret != this.caret_seen {
                    this.caret_seen = caret;
                    this.blame_caret_moved(cx);
                    cx.emit(EditorEvent::CaretMoved);
                }
            }),
            // The server forgets the document with its last tab.
            cx.on_release(|this, cx| this.detach_lang(cx)),
        ];
        let mut subscriptions = subscriptions;
        // Breakpoints and the debugger's line are drawn in the gutter.
        if let Some(marks) = crate::run::marks(cx) {
            subscriptions.push(cx.observe(&marks, |_, _, cx| cx.notify()));
        }
        // The Spring model read again: the file's marks may have changed.
        if let Some(spring) = crate::spring::spring(cx) {
            subscriptions.push(cx.observe(&spring, |this, _, cx| this.spring_model_changed(cx)));
        }
        let brackets = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        // Look at the file on disk now and then, for changes made elsewhere.
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(DISK_POLL).await;
                if this.update_in(cx, |this, window, cx| this.check_disk(window, cx)).is_err() {
                    return;
                }
            }
        });
        let mut this = Self {
            path: PathBuf::new(),
            state,
            saved: String::new(),
            dirty: false,
            preview: false,
            info: FileInfo::detect(""),
            root: None,
            error: None,
            soft_wrap: defaults.soft_wrap,
            conflict: false,
            deleted: false,
            untitled: None,
            disk: None,
            brackets: Some(brackets),
            bracket_pair: None,
            seen: (usize::MAX, 0),
            revision: 0,
            head: None,
            changes: Arc::new(Vec::new()),
            painted: Rc::new(RefCell::new(Vec::new())),
            lang: None,
            settings_file: None,
            problems: Vec::new(),
            hover: Default::default(),
            signature: None,
            _signature: None,
            signature_line: None,
            rename: None,
            choices: None,
            context: Default::default(),
            hint: None,
            _hint: None,
            _refactor: None,
            _format: None,
            class_file: None,
            review: None,
            queue: VecDeque::new(),
            touched: false,
            pinned: false,
            agent_lines: None,
            agent_seen: None,
            agent_edits: Arc::new(Vec::new()),
            agent_painted: Default::default(),
            agent_card: None,
            card_hovered: false,
            _agent_card_hide: None,
            blame: Default::default(),
            nav: Default::default(),
            claude_agent: None,
            presence: None,
            fades: Vec::new(),
            _fade_task: None,
            glide: Default::default(),
            flash: None,
            live: None,
            _live_task: None,
            claude_hold: None,
            claude_base: None,
            claude_hunks: Arc::new(Vec::new()),
            claude_diff: false,
            edited_at: None,
            writing: 0,
            _review_task: None,
            _flash_task: None,
            _diff: None,
            runnables: None,
            _runnables: None,
            gutter_menu: None,
            recording: None,
            lanes: Default::default(),
            gutter_pad: run_gutter::PLAIN_PAD,
            spring: None,
            spring_seen: 0,
            _spring: None,
            _spring_settle: None,
            impls: Default::default(),
            md_view: MdView::Editor,
            md_text: SharedString::default(),
            hints: Rc::new(Vec::new()),
            _hints: None,
            param_hints: Rc::new(Vec::new()),
            _param_hints: None,
            _param_settle: None,
            param_tries: 0,
            param_text: Default::default(),
            gutter_tip: None,
            caret_seen: 0,
            pending_scroll: None,
            landing: Default::default(),
            loading: false,
            pending_caret: None,
            pending_sync: None,
            after_load: Vec::new(),
            build_root: None,
            angular_root: None,
            on_disk: false,
            checking: false,
            close_if_gone: false,
            _load: None,
            focus: cx.focus_handle(),
            _poll: poll,
            _subscriptions: subscriptions,
        };
        this.load(path, window, cx);
        this
    }

    /// Signature help shows while the caret stays on the line it was asked on.
    fn follow_signature(&mut self, cx: &mut Context<Self>) {
        if self.signature.is_some() {
            let line = self.state.read(cx).cursor_position().line;
            if self.signature_line.is_some_and(|l| l != line) {
                self.signature = None;
                cx.notify();
            }
        }
    }

    /// Show the file at `path` in this tab instead (a preview tab moving on). The file is
    /// read off the UI thread; the tab shows it when it comes.
    pub fn load(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.detach_lang(cx);
        self.path = path.clone();
        self.loading = true;
        self.error = None;
        self.conflict = false;
        self.head = None;
        self.changes = Arc::new(Vec::new());
        self.runnables = None;
        self.spring = None;
        self.hints = Rc::new(Vec::new());
        self.param_hints = Rc::new(Vec::new());
        self.reset_blame();
        if path.as_os_str().is_empty() {
            // A tab about to show something else (a class file).
            self.loading = false;
            self._load = None;
            self.after_load.clear();
            cx.notify();
            return;
        }
        let host = crate::host::host(cx);
        let project = crate::lang::hub(cx).and_then(|h| h.read(cx).model.read(cx).project_root());
        let served = language_for(&path) == "java"
            || crate::spring::is_config_file(&path)
            || crate::lang::typescript::language_id(&path).is_some()
            || crate::lang::typescript::is_html(&path)
            || crate::lang::typescript::css_language_id(&path).is_some()
            || crate::lang::scala::is_scala(&path);
        let read = cx.background_executor().spawn(async move { Loaded::read(&*host, &path, project, served) });
        self._load = Some(cx.spawn_in(window, async move |this, cx| {
            let loaded = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.path == loaded.path && this.loading {
                    this.show_loaded(loaded, window, cx);
                }
            });
        }));
        cx.notify();
    }

    /// The file as [`Loaded::read`] found it, in the tab.
    fn show_loaded(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let gone = loaded.text.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if std::mem::take(&mut self.close_if_gone) && gone {
            self.loading = false;
            self._load = None;
            cx.emit(EditorEvent::Discarded);
            return;
        }
        let (text, error) = match loaded.text {
            Ok(text) => (text, None),
            Err(e) => (
                String::new(),
                Some(t!("editor-could-not-read", path = (loaded.path.display()).to_string(), e = e.to_string())),
            ),
        };
        self.on_disk = error.is_none();
        self.info = FileInfo::detect_or(&text, EditorDefaults::now(cx).tab_size);
        let info = self.info;
        let language = language_for(&loaded.path);
        self.gutter_pad = run_gutter::gutter_pad(&loaded.path);
        self.state.update(cx, |s, cx| {
            s.set_highlighter(language, cx);
            s.set_tab_size(TabSize { tab_size: info.width, hard_tabs: info.tabs }, cx);
            s.set_value(text.clone(), window, cx);
        });
        self.loading = false;
        self._load = None;
        self.root = loaded.root;
        self.disk = loaded.disk;
        self.build_root = loaded.build;
        self.angular_root = loaded.angular;
        self.saved = text;
        self.dirty = false;
        self.conflict = false;
        self.error = error;
        self.refresh_head(cx);
        self.attach_lang(cx);
        self.refresh_runnables(cx);
        self.refresh_spring(cx);
        self.refresh_impls(true, cx);
        self.param_tries = 0;
        self.refresh_param_hints(cx);
        if let Some(text) = self.pending_sync.take() {
            self.sync_from(&text, window, cx);
        }
        // The caret goes where it was asked (taking the keyboard, for a go to).
        if let Some((at, focus)) = self.pending_caret.take() {
            self.state.update(cx, |s, cx| {
                if focus {
                    s.set_cursor_position(at, window, cx);
                } else {
                    let offset = s.text().position_to_offset(&at);
                    s.set_selected_range(offset..offset, cx);
                }
            });
            self.caret_seen = self.state.read(cx).cursor();
            if focus {
                self.land(cx);
            }
        }
        if self.review.is_none() && !self.queue.is_empty() {
            self.next_review(window, cx);
        }
        for f in std::mem::take(&mut self.after_load) {
            f(self, window, cx);
        }
        cx.notify();
    }

    /// Run `f` once the tab shows its file: now, or when it has been read.
    pub fn after_load(
        &mut self,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            self.after_load.push(Box::new(f));
        } else {
            f(self, window, cx);
        }
    }

    /// Read the file as the last commit has it, then mark the gutter again.
    pub fn refresh_head(&mut self, cx: &mut Context<Self>) {
        self.refresh_blame(cx);
        let Some(root) = self.root.clone() else { return };
        let Ok(rel) = self.path.strip_prefix(&root).map(|p| p.to_string_lossy().replace('\\', "/")) else { return };
        let path = self.path.clone();
        let host = crate::host::host(cx);
        self._diff = Some(cx.spawn(async move |this, cx| {
            let head =
                cx.background_executor().spawn(async move { snout_core::gutter::head_text(&*host, &root, &rel) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.path == path {
                    this.head = head.map(Arc::new);
                    this.diff_now(cx);
                }
            });
        }));
    }

    /// Mark the gutter again once typing pauses.
    fn diff_soon(&mut self, cx: &mut Context<Self>) {
        if self.head.is_none()
            && self.changes.is_empty()
            && self.claude_base.is_none()
            && self.claude_hunks.is_empty()
            && self.agent_lines.is_none()
            && self.blame.data.is_none()
        {
            return;
        }
        self._diff = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let _ = this.update(cx, |this, cx| this.diff_now(cx));
        }));
    }

    /// Diff the text against the commit (off the main thread) and mark the gutter.
    fn diff_now(&mut self, cx: &mut Context<Self>) {
        let (head, base) = (self.head.clone(), self.claude_base.clone());
        if head.is_none() && !self.changes.is_empty() {
            self.changes = Arc::new(Vec::new());
            cx.notify();
        }
        if base.is_none() && !self.claude_hunks.is_empty() {
            self.claude_hunks = Arc::new(Vec::new());
            cx.notify();
        }
        let owners = self.agent_lines.clone();
        let started = owners.clone();
        let (blamed, decl_lang) = self.blame_for_diff(cx);
        if head.is_none() && base.is_none() && owners.is_none() && blamed.is_none() {
            return;
        }
        let rope = self.state.read(cx).text().clone();
        let text = rope.to_string();
        let revision = self.revision;
        self._diff = Some(cx.spawn(async move |this, cx| {
            let (changes, claude, owners, map, decls) = cx
                .background_executor()
                .spawn(async move {
                    let changes = head.map(|head| snout_core::gutter::line_changes(&head, &text));
                    let claude = base.map(|base| crate::claude_ide::review::hunks(&base, &text));
                    // Who wrote which lines, moved with what was typed since.
                    let owners = owners.map(|o| o.to(&text));
                    // The blamed lines, carried over to the text; the classes and methods.
                    let map = blamed.map(|a| snout_core::blame::map_lines(&a.blame.text, &text));
                    let decls = decl_lang.map(|l| blame::declarations(&text, l));
                    (changes, claude, owners, map, decls)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.revision == revision {
                    this.blame_settled(map, decls, rope);
                    // Not if the tab took other lines meanwhile (a newer record of the ledger's).
                    if let Some(o) = owners.filter(|_| same_lines(&this.agent_lines, &started)) {
                        let moved = this.agent_lines.as_ref().is_some_and(|c| !Arc::ptr_eq(&c.text, &o.text));
                        this.agent_lines = Some(o);
                        if moved {
                            cx.emit(EditorEvent::AgentLines);
                        }
                    }
                    if let Some(changes) = changes {
                        this.changes = Arc::new(changes);
                    }
                    if let Some(claude) = claude
                        && this.claude_base.is_some()
                    {
                        this.claude_hunks = Arc::new(claude);
                    }
                    cx.notify();
                }
            });
        }));
    }

    /// Read the file again, keeping the caret where it was.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.state.read(cx).cursor_position();
        let preview = self.preview;
        self.load(self.path.clone(), window, cx);
        self.preview = preview;
        self.pending_caret = Some((at, false));
    }

    /// Reload from Disk: look at the file now, whatever its time and length say. A tab
    /// without changes takes the text on disk; one with changes shows the bar that asks.
    /// The task ends with whether the file had changed; `None` when a look is on its way
    /// already (or there is nothing to look at).
    pub fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Task<bool>> {
        if self.checking {
            return None;
        }
        let known = self.disk.take();
        let look = self.look_at_disk(window, cx);
        if look.is_none() {
            self.disk = known;
        }
        look
    }

    /// Note the file's modification time and length as they are now (asked of the host off
    /// the UI thread; the disk check waits for it).
    pub(crate) fn take_disk_stamp(&mut self, cx: &mut Context<Self>) {
        self.conflict = false;
        if self.path.as_os_str().is_empty() {
            return;
        }
        let (host, path) = (crate::host::host(cx), self.path.clone());
        let stamp = cx.background_executor().spawn(async move { disk_stamp(&*host, &path) });
        self.checking = true;
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let disk = stamp.await;
            let _ = this.update(cx, |this, _| {
                this.checking = false;
                if this.path == path {
                    this.disk = disk;
                }
            });
        })
        .detach();
    }

    /// Keep this tab's text over what changed on disk; saving writes it.
    pub fn keep_mine(&mut self, cx: &mut Context<Self>) {
        self.conflict = false;
        let (host, path) = (crate::host::host(cx), self.path.clone());
        let stamp = cx.background_executor().spawn(async move { disk_stamp(&*host, &path) });
        cx.spawn(async move |this, cx| {
            let disk = stamp.await;
            let _ = this.update(cx, |this, _| this.disk = disk);
        })
        .detach();
        cx.notify();
    }

    /// If the file changed on disk: take the new text when this tab has no changes, or
    /// say so when it has. The host is asked off the UI thread.
    pub fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(look) = self.look_at_disk(window, cx) {
            look.detach();
        }
    }

    /// [`Self::check_disk`], as a task that ends with whether the file had changed (the tab
    /// took the new text, or shows the bar that asks). `None` when there is nothing to look
    /// at now.
    fn look_at_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Task<bool>> {
        if self.class_file.is_some() || self.loading || self.checking || self.conflict || self.live.is_some() {
            return None;
        }
        // Claude is changing the file: its report shows the change (for a while at most).
        if self.claude_hold.is_some_and(|t| t.elapsed() < claude::HOLD) {
            return None;
        }
        if self.path.as_os_str().is_empty() {
            return None;
        }
        self.checking = true;
        let (host, path, known) = (crate::host::host(cx), self.path.clone(), self.disk);
        let look = cx.background_executor().spawn(async move {
            let now = disk_stamp(&*host, &path);
            let text = (now.is_some() && now != known).then(|| host.read_to_string(&path).ok()).flatten();
            (now, text)
        });
        let path = self.path.clone();
        Some(cx.spawn_in(window, async move |this, cx| {
            let (now, text) = look.await;
            this.update_in(cx, |this, window, cx| {
                this.checking = false;
                if this.path != path || this.loading || this.conflict {
                    return false;
                }
                // Gone from disk: the tab keeps the text, unsaved, as it was.
                if now.is_none() {
                    if this.on_disk && !this.deleted {
                        this.deleted = true;
                        this.dirty = true;
                        this.disk = None;
                        cx.emit(EditorEvent::Changed);
                        cx.notify();
                        return true;
                    }
                    return false;
                }
                // Back on disk: unsaved only if it differs from what came back.
                if this.deleted {
                    this.deleted = false;
                    this.on_disk = true;
                    this.dirty = this.text(cx) != this.saved;
                    cx.notify();
                }
                if now == this.disk {
                    return false;
                }
                this.disk = now;
                let Some(text) = text else { return false };
                if text == this.saved {
                    return false;
                }
                if this.dirty {
                    this.conflict = true;
                    cx.notify();
                    return true;
                }
                // Only what changed goes into the tab: setting the whole text afresh would drop
                // its highlighting and the language server's colours and marks, and repaint
                // every line (a blink on each change made elsewhere). An agent at work plays
                // its change out, in its colour; otherwise the text simply takes it.
                let before = this.text(cx);
                let writer = cx
                    .try_global::<crate::agents::Watching>()
                    .and_then(|w| w.0.clone())
                    .map(|a| claude::Writer::of(&a, &palette(cx)));
                if writer.is_some() {
                    this.animate_edit(&text, true, writer, window, cx);
                } else {
                    this.saved = text.clone();
                    this.write_quietly(&text, window, cx);
                }
                this.disk = now;
                cx.emit(EditorEvent::Reloaded(before));
                true
            })
            .unwrap_or(false)
        }))
    }

    /// Frame the bracket at the caret and its match, once per caret move or edit.
    fn match_brackets(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let caret = state.cursor();
        if self.seen == (caret, self.revision) {
            return;
        }
        self.seen = (caret, self.revision);
        let text = state.text();
        // Look in a window around the caret, cut at characters.
        let snap = |at: usize| text.char_index_to_offset(text.offset_to_char_index(at));
        let start = snap(caret.saturating_sub(BRACKET_REACH));
        let end = snap((caret + BRACKET_REACH).min(text.len()));
        let window = text.slice(start..end).to_string();
        let pair =
            editing::matching_bracket(&window, caret - start, BRACKET_REACH).map(|(a, b)| (a + start, b + start));
        if pair == self.bracket_pair {
            return;
        }
        self.bracket_pair = pair;
        let p = palette(cx);
        let color = mix(p.fg, 0.45, p.panel);
        let frames = pair
            .map(|(a, b)| {
                [a, b]
                    .map(|at| {
                        RangeDecoration::new(at..at + 1).with_style(RangeDecorationStyle::Frame).with_color(color)
                    })
                    .to_vec()
            })
            .unwrap_or_default();
        if let Some(brackets) = self.brackets.clone() {
            brackets.set(frames, cx);
        }
    }

    /// Replace a part of the text and select what the edit says, as one undo step.
    fn apply(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.set_selected_range(edit.range.clone(), cx);
            s.replace(edit.text, window, cx);
            s.set_selected_range(edit.select, cx);
        });
    }

    /// The text and the selection, for the line commands.
    fn text_and_selection(&self, cx: &App) -> (String, std::ops::Range<usize>) {
        let s = self.state.read(cx);
        (s.text().to_string(), s.selected_range())
    }

    pub fn toggle_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, sel) = self.text_and_selection(cx);
        let ext = self.path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        let edit = match language_for(&self.path) {
            // SCSS and Less have line comments; plain CSS only `/* */`.
            "css" if ext == "scss" || ext == "less" => editing::toggle_comment(&text, sel, "//"),
            "css" => editing::toggle_block_comment(&text, sel, "/*", "*/"),
            "html" => editing::toggle_block_comment(&text, sel, "<!--", "-->"),
            language => {
                let Some(prefix) = editing::comment_prefix(language) else { return };
                editing::toggle_comment(&text, sel, prefix)
            }
        };
        self.apply(edit, window, cx);
    }

    pub fn duplicate_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, sel) = self.text_and_selection(cx);
        self.apply(editing::duplicate(&text, sel), window, cx);
    }

    pub fn move_lines(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (text, sel) = self.text_and_selection(cx);
        if let Some(edit) = editing::move_lines(&text, sel, up) {
            self.apply(edit, window, cx);
        }
    }

    /// Take the settings' soft wrap and whitespace.
    pub fn apply_defaults(&mut self, d: EditorDefaults, window: &mut Window, cx: &mut Context<Self>) {
        self.soft_wrap = d.soft_wrap;
        self.state.update(cx, |s, cx| {
            s.set_soft_wrap(d.soft_wrap, window, cx);
            s.set_show_whitespaces(d.show_whitespace, window, cx);
        });
        self.refresh_blame(cx);
        self.diff_soon(cx);
        cx.notify();
    }

    pub fn toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.soft_wrap = !self.soft_wrap;
        let wrap = self.soft_wrap;
        self.state.update(cx, |s, cx| s.set_soft_wrap(wrap, window, cx));
        cx.notify();
    }

    /// The text as the file on disk has it (as last read or written).
    pub fn saved_text(&self) -> &str {
        &self.saved
    }

    /// The number of lines in the file.
    pub fn line_count(&self, cx: &App) -> usize {
        self.state.read(cx).text().lines_len()
    }

    /// Write the text to the file, off the UI thread. The task says whether it was written;
    /// the tab stays dirty until it is.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        self.save_making_folder(false, cx)
    }

    /// Whether autosave may write this tab: unsaved, a file on disk, and nothing for the user
    /// to settle first (a conflict with the disk, an agent's changes under review or playing out).
    pub fn may_autosave(&self) -> bool {
        self.dirty
            && self.untitled.is_none()
            && !self.deleted
            && self.class_file.is_none()
            && !self.loading
            && !self.checking
            && !self.conflict
            && self.review.is_none()
            && self.queue.is_empty()
            && !(self.claude_base.is_some() && !self.claude_hunks.is_empty())
            && self.live.is_none()
            && !self.claude_hold.is_some_and(|t| t.elapsed() < claude::HOLD)
            && !self.path.as_os_str().is_empty()
    }

    /// Save on its own (Settings ▸ Editor ▸ Saving): only what [`Self::may_autosave`] allows,
    /// and only while the file on disk is still the one read, so a change made elsewhere is
    /// left for the conflict bar, never written over. The task ends once it is written.
    pub fn autosave(&mut self, cx: &mut Context<Self>) -> Task<()> {
        if !self.may_autosave() {
            return Task::ready(());
        }
        let (host, path, known) = (crate::host::host(cx), self.path.clone(), self.disk);
        let look = cx.background_executor().spawn(async move { disk_stamp(&*host, &path) });
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let now = look.await;
            let save = this.update(cx, |this, cx| {
                (this.path == path && now == known && this.may_autosave()).then(|| this.save(cx))
            });
            if let Ok(Some(save)) = save {
                save.await;
            }
        })
    }

    /// [`Self::save`], making the file's folder first when `make_folder` (a new file).
    pub fn save_making_folder(&mut self, make_folder: bool, cx: &mut Context<Self>) -> Task<bool> {
        if self.class_file.is_some() || self.loading {
            return Task::ready(!self.dirty);
        }
        if self.untitled.is_some() {
            return self.save_untitled(cx);
        }
        let text = self.state.read(cx).value().to_string();
        let (host, path, data) = (crate::host::host(cx), self.path.clone(), text.clone());
        let write = cx.background_executor().spawn(async move {
            if make_folder && let Some(dir) = path.parent() {
                host.create_dir_all(dir)?;
            }
            host.write(&path, data.as_bytes())?;
            Ok::<_, std::io::Error>(disk_stamp(&*host, &path))
        });
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let written = write.await;
            this.update(cx, |this, cx| {
                if this.path != path {
                    return false;
                }
                let ok = written.is_ok();
                this.saved_as(text, written, cx);
                ok
            })
            .unwrap_or(false)
        })
    }

    /// Save a new file (Untitled-N): the system's save dialog asks for its name and folder (the
    /// project's, to start), and the tab becomes that file. Cancelled, it stays unsaved.
    fn save_untitled(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let start = crate::lang::hub(cx)
            .and_then(|h| h.read(cx).model.read(cx).project_root())
            .unwrap_or_else(|| crate::host::host(cx).info().home.clone());
        let name = self.tab_name().to_string();
        let asked = cx.prompt_for_new_path(&start, Some(&name));
        let host = crate::host::host(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = asked.await else { return false };
            let Ok(text) = this.update(cx, |this, cx| this.text(cx)) else { return false };
            let write = cx.background_executor().spawn({
                let (host, path, text) = (host.clone(), path.clone(), text.clone());
                async move {
                    host.write(&path, text.as_bytes())?;
                    let root = path.ancestors().skip(1).find(|d| host.exists(&d.join(".git"))).map(Path::to_owned);
                    Ok::<_, std::io::Error>((disk_stamp(&*host, &path), root))
                }
            });
            let written = write.await;
            this.update(cx, |this, cx| {
                let ok = written.is_ok();
                let written = written.map(|(disk, root)| {
                    // The tab is the file now: its name, its language, its server.
                    this.untitled = None;
                    this.path = path.clone();
                    this.root = root;
                    this.on_disk = true;
                    this.gutter_pad = run_gutter::gutter_pad(&path);
                    let language = language_for(&path);
                    this.state.update(cx, |s, cx| s.set_highlighter(language, cx));
                    disk
                });
                this.saved_as(text, written, cx);
                if ok {
                    this.refresh_head(cx);
                    this.attach_lang(cx);
                }
                ok
            })
            .unwrap_or(false)
        })
    }

    /// A write of `text` ended as `written` says.
    fn saved_as(&mut self, text: String, written: std::io::Result<Option<(SystemTime, u64)>>, cx: &mut Context<Self>) {
        match written {
            Ok(disk) => {
                self.disk = disk;
                self.on_disk = true;
                self.conflict = false;
                if let Some(link) = &self.lang
                    && let Some(hub) = link.hub.upgrade()
                {
                    let uri = link.uri.clone();
                    hub.update(cx, |h, _| h.saved(&uri));
                }
                cx.emit(EditorEvent::Saved);
                // A saved Scala file: the engine compiles the Scala again.
                if self.path.extension().is_some_and(|e| e == "scala")
                    && let Some(runs) = crate::run::runs(cx)
                {
                    let path = self.path.clone();
                    runs.update(cx, |r, cx| r.scala_changed(&path, cx));
                }
                self.deleted = false;
                // Typed on while it was written: still dirty.
                let now = self.state.read(cx).text();
                self.dirty = now.len() != text.len() || *now != text.as_str();
                self.saved = text;
                self.refresh_runnables(cx);
                self.refresh_spring(cx);
                self.refresh_impls(true, cx);
                // A save may follow a commit made elsewhere: the blame is checked against HEAD.
                self.refresh_blame(cx);
                if let Some(spring) = crate::spring::spring(cx) {
                    let path = self.path.clone();
                    spring.update(cx, |s, cx| s.file_saved(&path, cx));
                }
                self.preview = false;
                self.error = None;
            }
            Err(e) => {
                self.error =
                    Some(t!("editor-could-not-save", path = (self.path.display()).to_string(), e = e.to_string()))
            }
        }
        cx.notify();
    }

    /// When the file was last read or written (its modification time and length).
    pub fn disk_stamp(&self) -> Option<(SystemTime, u64)> {
        self.disk
    }

    /// Whether the file was there when last read or written.
    pub fn on_disk(&self) -> bool {
        self.on_disk
    }

    /// Take `text` from the other view of this file (a split), changing only what
    /// differs, so this view's caret and scroll stay where they are.
    pub fn sync_from(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            self.pending_sync = Some(text.to_owned());
            return;
        }
        let (range, insert) = {
            let mine = self.state.read(cx).text();
            if mine.len() == text.len() && *mine == text {
                return;
            }
            let mine = mine.to_string();
            let (a, b) = (mine.as_bytes(), text.as_bytes());
            let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
            while !mine.is_char_boundary(start) || !text.is_char_boundary(start) {
                start -= 1;
            }
            let max_tail = a.len().min(b.len()) - start;
            let mut tail = a.iter().rev().zip(b.iter().rev()).take(max_tail).take_while(|(x, y)| x == y).count();
            while !mine.is_char_boundary(a.len() - tail) || !text.is_char_boundary(b.len() - tail) {
                tail -= 1;
            }
            (start..a.len() - tail, text[start..b.len() - tail].to_owned())
        };
        self.state.update(cx, |s, cx| {
            let sel = s.selected_range();
            let delta = insert.len() as isize - range.len() as isize;
            let shift = |p: usize| if p >= range.end { (p as isize + delta) as usize } else { p.min(range.start) };
            s.set_selected_range(range.clone(), cx);
            s.replace(insert, window, cx);
            s.set_selected_range(shift(sel.start)..shift(sel.end), cx);
        });
    }

    /// The other view of this file saved it (the file then had `disk`): this one is saved too.
    pub fn mark_saved(&mut self, disk: Option<(SystemTime, u64)>, cx: &mut Context<Self>) {
        self.saved = self.text(cx);
        self.disk = disk;
        self.on_disk = true;
        self.deleted = false;
        self.dirty = false;
        self.conflict = false;
        cx.notify();
    }

    /// Drop the unsaved changes (the window is closing without saving them).
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.dirty = false;
        cx.notify();
    }

    /// Keep the tab: it stops being the preview.
    pub fn pin(&mut self, cx: &mut Context<Self>) {
        if self.preview {
            self.preview = false;
            cx.notify();
        }
    }

    /// Pin the tab to the front of the bar, or unpin it. A pinned tab is kept, never a preview.
    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        if pinned {
            self.preview = false;
        }
        cx.notify();
    }

    /// Put the caret on `line` (from 0), at `column`, and give the editor the keyboard.
    /// Put the caret on `line` and `column` (from 0) and the view's top `scroll` pixels down,
    /// as a saved session had them, without taking the keyboard.
    /// Be the new file Untitled-`n` again, with the `text` it had (unsaved, if there is any).
    pub fn restore_untitled(&mut self, n: usize, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.untitled = Some(n);
        self.dirty = !text.is_empty();
        self.state.update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
    }

    pub fn restore_view(&mut self, line: u32, column: u32, scroll: f32, cx: &mut Context<Self>) {
        // The view scrolls once it has been laid out (see `render`).
        self.pending_scroll = Some(scroll);
        if self.loading {
            self.pending_caret = Some((Position::new(line, column), false));
            return;
        }
        self.state.update(cx, |s, cx| {
            let offset = s.text().position_to_offset(&Position::new(line, column));
            s.set_selected_range(offset..offset, cx);
        });
        self.caret_seen = self.state.read(cx).cursor();
        // The view scrolls once it has been laid out (see `render`).
        self.pending_scroll = Some(scroll);
        cx.notify();
    }

    /// A jump within the file is about to move the caret: Back comes back to where it is.
    pub fn note_jump(&mut self, cx: &mut Context<Self>) {
        let at = self.state.read(cx).cursor_position();
        cx.emit(EditorEvent::Jumped(at));
    }

    /// Put the caret on `line` and `column` (from 0), take the keyboard, and land there: the
    /// line to the middle of the view, the word lit up for a moment.
    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            self.pending_caret = Some((Position::new(line, column), true));
            return;
        }
        self.state.update(cx, |s, cx| {
            s.set_cursor_position(Position::new(line, column), window, cx);
            s.focus(window, cx);
        });
        self.land(cx);
    }

    /// The text in the editor.
    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).value().to_string()
    }

    /// The file's name, as its tab shows it.
    pub fn name(&self) -> SharedString {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into()
    }

    /// The name its tab shows: the file's, or Untitled-N for a new file not saved yet.
    pub fn tab_name(&self) -> SharedString {
        match self.untitled {
            Some(n) => t!("editor-untitled", n = n).into(),
            None => self.name(),
        }
    }

    /// The folders from the repository down to the file, then the file.
    pub fn crumbs(&self) -> Vec<String> {
        let rel = match &self.root {
            Some(root) => self.path.strip_prefix(root).unwrap_or(&self.path),
            None => self.path.file_name().map(Path::new).unwrap_or(&self.path),
        };
        let mut out: Vec<String> = Vec::new();
        if let Some(root) = &self.root {
            out.push(crate::model::Model::dir_name(root));
        }
        out.extend(rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()));
        out
    }
}

impl EditorPanel {
    /// The warning when the file changed on disk under unsaved changes.
    fn conflict_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id("conflict")
            .flex_none()
            .mx(px(8.))
            .mb(px(4.))
            .px(px(10.))
            .py(px(5.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(6.))
            .bg(p.wash(p.warn))
            .border_1()
            .border_color(mix(p.warn, 0.4, p.panel))
            .child(crate::art::glyph(snout_core::art::Glyph::Alert, 14., p.warn))
            .child(div().flex_1().child(crate::look::text(ts!("editor-this-file-changed-on-disk-and-this-tab"))))
            .child(
                look::small_button(
                    "conflict-reload",
                    crate::components::IconName::RefreshCw,
                    ts!("editor-reload-from-disk"),
                    &p,
                )
                .on_click(cx.listener(|this, _, w, cx| this.reload(w, cx))),
            )
            .child(
                look::small_button(
                    "conflict-keep",
                    crate::components::IconName::Save,
                    ts!("editor-keep-my-changes"),
                    &p,
                )
                .on_click(cx.listener(|this, _, _, cx| this.keep_mine(cx))),
            )
    }
}

impl EditorPanel {
    /// The Git marks in the gutter, drawn over the editor beside the line numbers and
    /// placed from the editor's own line layout, so they follow scrolling, folding and
    /// wrapping.
    fn gutter(&self, cx: &App) -> impl IntoElement {
        let p = palette(cx);
        let colors = [p.added, p.modified, p.removed];
        // Under review, the gutter shows the proposed change instead of Git's.
        let changes = self.review_gutter().map_or_else(|| self.changes.clone(), Arc::new);
        let (state, painted) = (self.state.clone(), self.painted.clone());
        // In a lane of their own, left of Git's bars: the lines the agents wrote.
        let lane = self.agent_lane(cx);
        let (agent_painted, panel) = (self.agent_painted.clone(), p.panel);
        let glyph_font = look::ui_font(cx);
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let marks = gutter_marks(state.read(cx), &changes);
                for (kind, b) in &marks {
                    let color = match kind {
                        LineChangeKind::Added => colors[0],
                        LineChangeKind::Modified => colors[1],
                        LineChangeKind::Deleted => colors[2],
                    };
                    paint_mark(*kind, *b, color, window);
                }
                *painted.borrow_mut() = marks;
                let drawn = claude::paint_lane(&state, &lane, panel, &glyph_font, window, cx);
                *agent_painted.borrow_mut() = drawn;
            },
        )
        .absolute()
        .inset_0()
    }
}

/// A mark in the gutter: what changed, and where it is drawn.
pub type GutterMark = (LineChangeKind, Bounds<Pixels>);

/// Width of a gutter mark, and how far left of the code it sits.
const MARK_W: f32 = 3.;
const MARK_GAP: f32 = 6.;

/// Where the gutter marks of `changes` go in the editor's last layout: one bar per run
/// of visible changed lines, and a small wedge where lines were removed.
pub fn gutter_marks(state: &EditorState, changes: &[LineChange]) -> Vec<GutterMark> {
    let Some(rows) = state.visible_row_range() else { return Vec::new() };
    let Some(line_height) = state.line_height() else { return Vec::new() };
    let text = state.text();
    let lines = text.lines_len();
    let map = state.display_map();
    let first = map.display_row_to_buffer_line(rows.start);
    let last = (map.display_row_to_buffer_line(rows.end.saturating_sub(1).max(rows.start)) + 1).min(lines);
    let scroll_x = state.scroll_offset().x.min(px(0.));
    let top_of = |line: usize| -> Option<(Pixels, Pixels)> {
        let at = text.line_start_offset(line.min(lines.saturating_sub(1)));
        let b = state.range_to_bounds(&(at..at))?;
        let x = b.left() - scroll_x - px(MARK_GAP + MARK_W);
        Some(if line >= lines { (x, b.top() + line_height) } else { (x, b.top()) })
    };
    let mut out = Vec::new();
    for c in changes {
        if c.kind == LineChangeKind::Deleted {
            if (first..=last).contains(&c.lines.start)
                && let Some((x, y)) = top_of(c.lines.start)
            {
                out.push((c.kind, Bounds::new(point(x - px(1.), y - px(4.)), size(px(6.), px(8.)))));
            }
            continue;
        }
        let (a, b) = (c.lines.start.max(first), c.lines.end.min(last));
        if a >= b {
            continue;
        }
        let (Some((x, top)), Some((_, bottom))) = (top_of(a), top_of(b - 1)) else { continue };
        out.push((c.kind, Bounds::new(point(x, top), size(px(MARK_W), bottom + line_height - top))));
    }
    out
}

fn paint_mark(kind: LineChangeKind, b: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    if kind == LineChangeKind::Deleted {
        let mut path = gpui::PathBuilder::fill();
        path.move_to(b.origin);
        path.line_to(point(b.right(), b.center().y));
        path.line_to(b.bottom_left());
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    } else {
        window.paint_quad(gpui::fill(b, color).corner_radii(px(1.5)));
    }
}

/// A file's modification time and length, to notice changes made elsewhere.
/// What a tab shows of a file, as read from the host off the UI thread.
struct Loaded {
    path: PathBuf,
    text: std::io::Result<String>,
    /// The repository the file is in.
    root: Option<PathBuf>,
    disk: Option<(SystemTime, u64)>,
    /// The Gradle build it belongs to (within `project`), for a file a server may serve.
    build: Option<PathBuf>,
    /// The Angular workspace of a TypeScript or HTML file.
    angular: Option<PathBuf>,
}

impl Loaded {
    fn read(host: &dyn snout_host::Host, path: &Path, project: Option<PathBuf>, served: bool) -> Self {
        let text = host.read_to_string(path);
        let root = path.ancestors().skip(1).find(|d| host.exists(&d.join(".git"))).map(Path::to_owned);
        let disk = disk_stamp(host, path);
        // The build of a Java file; the TypeScript project of a TypeScript, JavaScript,
        // HTML or style file, and the Angular workspace it lies in.
        let web = crate::lang::typescript::language_id(path).is_some()
            || crate::lang::typescript::is_html(path)
            || crate::lang::typescript::css_language_id(path).is_some();
        let build = if web {
            served.then(|| crate::lang::typescript::project_root(host, path, project.as_deref())).flatten()
        } else {
            served.then(|| crate::lang::java::gradle_root(host, path, project.as_deref())).flatten()
        };
        let angular =
            (served && web).then(|| crate::lang::typescript::angular_root(host, path, project.as_deref())).flatten();
        Loaded { path: path.to_owned(), text, root, disk, build, angular }
    }
}

fn disk_stamp(host: &dyn snout_host::Host, path: &Path) -> Option<(SystemTime, u64)> {
    let m = host.metadata(path).ok()?;
    Some((m.modified?, m.len))
}

impl gpui_component::dock::BasePanel for EditorPanel {
    fn panel_name(&self) -> &'static str {
        PANEL_NAME
    }

    fn dump(&self, cx: &App) -> PanelState {
        let mut state = PanelState::new(PANEL_NAME);
        let mut info = match (&self.class_file, self.untitled) {
            (Some((uri, root)), _) => serde_json::json!({ "path": self.path, "classFile": uri.as_str(), "root": root }),
            // A new file not saved yet keeps its text with the layout, to come back as it was.
            (None, Some(n)) => serde_json::json!({ "path": "", "untitled": n, "text": self.text(cx) }),
            (None, None) => serde_json::json!({ "path": self.path }),
        };
        // Where the caret and the view were, to come back to them.
        let s = self.state.read(cx);
        let at = s.cursor_position();
        info["line"] = at.line.into();
        info["column"] = at.character.into();
        let scroll = self.pending_scroll.unwrap_or(f32::from(-s.scroll_offset().y));
        info["scroll"] = scroll.max(0.).round().into();
        if self.pinned {
            info["pinned"] = true.into();
        }
        state.info = PanelInfo::panel(info);
        state
    }
}

impl gpui::EventEmitter<gpui_component::dock::PanelEvent> for EditorPanel {}

impl gpui::Focusable for EditorPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.md_focus().unwrap_or_else(|| self.state.read(cx).focus_handle(cx))
    }
}

impl gpui_component::dock::Panel for EditorPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        EditorPanel::tab_name(self)
    }

    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(EditorPanel::tab_name(self))
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

/// The file an editor tab in a saved layout had open.
pub fn saved_path(state: &PanelState) -> Option<PathBuf> {
    match &state.info {
        PanelInfo::Panel(v) => v.get("path").and_then(|p| p.as_str()).map(PathBuf::from),
        _ => None,
    }
}

/// Where the caret (line and column, from 0) and the view's top (in pixels) were in an
/// editor tab of a saved layout.
pub fn saved_view(state: &PanelState) -> Option<(u32, u32, f32)> {
    match &state.info {
        PanelInfo::Panel(v) => {
            let n = |k: &str| v.get(k).and_then(|n| n.as_u64()).and_then(|n| u32::try_from(n).ok());
            let scroll = v.get("scroll").and_then(|s| s.as_f64()).unwrap_or(0.) as f32;
            Some((n("line")?, n("column").unwrap_or(0), scroll.max(0.)))
        }
        _ => None,
    }
}

/// The same record of who wrote which lines (or none on both).
fn same_lines(a: &Option<crate::claude_ide::ledger::Owners>, b: &Option<crate::claude_ide::ledger::Owners>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(&a.lines, &b.lines) && Arc::ptr_eq(&a.text, &b.text),
        (None, None) => true,
        _ => false,
    }
}

/// The number and text of a new file not saved yet (Untitled-N) in a saved layout.
pub fn saved_untitled(state: &PanelState) -> Option<(usize, String)> {
    match &state.info {
        PanelInfo::Panel(v) => {
            let n = v.get("untitled").and_then(|n| n.as_u64()).and_then(|n| usize::try_from(n).ok())?;
            Some((n, v.get("text").and_then(|t| t.as_str()).unwrap_or_default().to_owned()))
        }
        _ => None,
    }
}

/// Whether an editor tab in a saved layout was pinned.
pub fn saved_pinned(state: &PanelState) -> bool {
    match &state.info {
        PanelInfo::Panel(v) => v.get("pinned").and_then(|p| p.as_bool()).unwrap_or(false),
        _ => false,
    }
}

/// The class file (its URI and build) an editor tab in a saved layout showed.
pub fn saved_class_file(state: &PanelState) -> Option<(lsp_types::Uri, PathBuf)> {
    use std::str::FromStr as _;
    match &state.info {
        PanelInfo::Panel(v) => {
            let uri = v.get("classFile").and_then(|u| u.as_str()).and_then(|u| lsp_types::Uri::from_str(u).ok())?;
            let root = v.get("root").and_then(|r| r.as_str()).map(PathBuf::from)?;
            Some((uri, root))
        }
        _ => None,
    }
}

impl Render for EditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.state.read(cx).line_height().is_some()
            && !self.loading
            && let Some(scroll) = self.pending_scroll.take()
        {
            self.state.update(cx, |s, cx| s.set_scroll_offset(gpui::point(px(0.), px(-scroll)), cx));
        }
        // A jump's place comes to the middle (after a restored scroll, which it overrides).
        self.reveal_now(window, cx);
        let p = palette(cx);
        let reviewing = self.review.is_some();
        let has_lang = self.lang.is_some();
        // What Run and Debug in the menu start: what the caret is in.
        let run_label = self.runnables.as_ref().and_then(|r| {
            let line = self.state.read(cx).cursor_position().line;
            r.at_line(line).map(crate::run::Target::menu_label)
        });
        let this = cx.weak_entity();
        let chip = self.presence_chip(cx);
        // The annotation column's width, and an earlier revision showing in its place.
        let col = self.blame_width(cx);
        let rev_state = self.revision_state();
        let revisioning = rev_state.is_some();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.panel)
            .key_context(if reviewing { "EditorPanel ClaudeReview" } else { "EditorPanel" })
            .when(reviewing, |d| {
                d.on_action(cx.listener(|this, _: &AcceptChanges, w, cx| this.accept_review(w, cx)))
                    .on_action(cx.listener(|this, _: &RejectChanges, w, cx| this.reject_review(w, cx)))
            })
            .map(|d| self.claude_actions(d, cx))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx).detach()))
            .on_action(cx.listener(|this, _: &ToggleComment, w, cx| this.toggle_comment(w, cx)))
            .on_action(cx.listener(|this, _: &DuplicateLine, w, cx| this.duplicate_line(w, cx)))
            .on_action(cx.listener(|this, _: &MoveLineUp, w, cx| this.move_lines(true, w, cx)))
            .on_action(cx.listener(|this, _: &MoveLineDown, w, cx| this.move_lines(false, w, cx)))
            .on_action(cx.listener(|this, _: &ToggleSoftWrap, w, cx| this.toggle_soft_wrap(w, cx)))
            .on_action(cx.listener(|this, _: &ShowContextActions, w, cx| this.show_context_actions(w, cx)))
            .on_action(cx.listener(|this, _: &TabAcceptsCompletion, w, cx| this.tab(w, cx)))
            .on_action(cx.listener(|this, _: &ApplyTopFix, w, cx| this.apply_top_fix(w, cx)))
            .on_action(cx.listener(|this, _: &AnnotateWithGitBlame, _, cx| this.toggle_blame(cx)))
            .on_action(cx.listener(|this, _: &GoToDeclaration, w, cx| this.go_to_declaration(None, w, cx)))
            .on_action(cx.listener(|this, _: &GoToImplementations, w, cx| this.go_to_implementations(None, w, cx)))
            .on_action(cx.listener(|this, _: &ToggleMarkdownPreview, w, cx| this.toggle_markdown_preview(w, cx)))
            .on_action(cx.listener(|this, a: &BreakpointConditionAt, w, cx| this.condition_at_line(a.0, w, cx)))
            // GPUI Kit's Quick Fix shows the context actions too.
            .on_action(
                cx.listener(|this, _: &gpui_component::input::ToggleCodeActions, w, cx| {
                    this.show_context_actions(w, cx)
                }),
            )
            .when(self.lang.is_some(), |d| {
                d.on_action(cx.listener(|this, _: &FindReferences, _, cx| this.find_references(cx)))
                    .on_action(cx.listener(|this, _: &RenameSymbol, w, cx| this.start_rename(w, cx)))
                    .on_action(cx.listener(|this, _: &FormatDocument, w, cx| this.format_document(w, cx)))
                    .on_action(cx.listener(|this, _: &FormatSelection, w, cx| this.format_selection(w, cx)))
                    .on_action(cx.listener(|this, _: &OrganizeImports, _, cx| this.organize_imports(cx)))
                    .on_action(cx.listener(|this, _: &ShowSignature, _, cx| this.ask_signature(cx)))
                    .on_action(cx.listener(|this, _: &CancelRename, w, cx| this.cancel_rename(w, cx)))
                    .on_action(
                        cx.listener(|this, _: &ExtractMethod, w, cx| this.refactor(Refactoring::ExtractMethod, w, cx)),
                    )
                    .on_action(cx.listener(|this, _: &ExtractVariable, w, cx| {
                        this.refactor(Refactoring::ExtractVariable, w, cx)
                    }))
                    .on_action(cx.listener(|this, _: &ExtractConstant, w, cx| {
                        this.refactor(Refactoring::ExtractConstant, w, cx)
                    }))
                    .on_action(
                        cx.listener(|this, _: &ExtractField, w, cx| this.refactor(Refactoring::ExtractField, w, cx)),
                    )
                    .on_action(cx.listener(|this, _: &Inline, w, cx| this.refactor(Refactoring::Inline, w, cx)))
            })
            .when_some(self.error.clone(), |d, e| {
                d.child(div().px(px(12.)).py(px(4.)).text_color(p.error).child(crate::look::text(e)))
            })
            .when(self.conflict, |d| d.child(self.conflict_bar(cx)))
            .children(self.review_bar(cx))
            .children(self.claude_bar(cx))
            .children(self.revision_bar(cx))
            .children(self.record_bar(cx))
            .child(
                self.with_markdown_preview(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .font_family(look::mono_font(cx))
                        .id("editor-body")
                        .debug_selector(|| "editor-body".into())
                        .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, w, cx| {
                            this.nav_hover(e.position, e.modifiers, w, cx);
                            this.gutter_hover(e.position, cx);
                            this.blame_hover(e.position, cx);
                            this.hover_move(e.position, e.modifiers, e.pressed_button.is_some(), cx);
                        }))
                        .on_modifiers_changed(cx.listener(|this, e: &gpui::ModifiersChangedEvent, w, cx| {
                            if let Some(at) = this.hover.last {
                                this.nav_hover(at, e.modifiers, w, cx);
                            }
                            this.hover_modifiers(e.modifiers, cx)
                        }))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if !*hovered && this.gutter_tip.take().is_some() {
                                cx.notify();
                            }
                            if !*hovered {
                                this.hover_left(cx);
                            }
                        }))
                        .capture_any_mouse_down(cx.listener(|this, e: &gpui::MouseDownEvent, window, cx| {
                            if this.blame_press(e, window, cx)
                                || this.bulb_press(e, window, cx)
                                || this.gutter_press(e, window, cx)
                                || this.nav_click(e, window, cx)
                            {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }))
                        // Laid out once the file is read, so the first layout is of its text (the
                        // caret asked for scrolls into view on it).
                        // An earlier revision, annotated, read only.
                        .when_some(rev_state, |d, rev| {
                            d.child(
                                Editor::new(&rev)
                                    .appearance(false)
                                    .pl(px(col + run_gutter::PLAIN_PAD))
                                    .h_full()
                                    .text_size(px(font_size(cx))),
                            )
                        })
                        .when(!self.loading && !revisioning, |d| {
                            d.child(
                                // The gutter's lanes (problems, run icons, Spring marks) take a
                                // strip left of the line numbers.
                                Editor::new(&self.state)
                                    .appearance(false)
                                    .pl(px(self.gutter_pad + col))
                                    .h_full()
                                    .text_size(px(font_size(cx)))
                                    // The engine's own menu is the system's, which takes no icons:
                                    // it is left empty, and the right click opens ours instead.
                                    .context_menu(move |menu, window, cx| {
                                        if let Some(this) = this.upgrade() {
                                            let run = run_label.clone();
                                            this.update(cx, |e, cx| e.open_context_menu(has_lang, run, window, cx));
                                        }
                                        menu
                                    }),
                            )
                        })
                        .when(!revisioning, |d| {
                            d.children(self.claude_overlay(cx))
                                .child(self.gutter(cx))
                                // The gutter's lanes, right of the annotation column.
                                .child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .right_0()
                                        .left(px(col))
                                        .child(self.problem_marks(cx))
                                        .child(self.run_gutter(cx))
                                        .child(self.impl_gutter(cx))
                                        .child(self.spring_gutter(cx)),
                                )
                                .child(self.end_of_line_hints(cx))
                                .children(self.blame_hints(cx))
                        })
                        .children(self.blame_column(cx))
                        .children(self.spring_tooltip(cx))
                        .children(self.gutter_popup(cx))
                        .children(self.signature_popup(cx))
                        .children(self.inspections(cx))
                        .children(self.rename_box(cx))
                        .children(self.hint_popup(cx))
                        .children(self.choices_popup(cx))
                        .children(self.card_view(cx))
                        .children(self.actions_view(cx))
                        .children(chip)
                        .children(self.agent_card_view(cx))
                        .children(self.blame_card_view(cx))
                        .children(self.authors_view(cx))
                        .children(self.nav_link_view(cx))
                        .children(self.nav_popup_view(cx))
                        .children(self.context.render(cx))
                        .into_any_element(),
                    cx,
                ),
            )
    }
}

impl EditorPanel {
    /// Open the right click's menu where the pointer is: Run and Debug for what the caret is
    /// in (`run`, its name), the code's own items, sending the selection to Claude Code, and
    /// the clipboard. Its actions go to the editor.
    pub fn open_context_menu(&mut self, lang: bool, run: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        self.open_context_menu_at(at, lang, run, window, cx);
    }

    /// The right click's menu at `at` (window coordinates).
    pub fn open_context_menu_at(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        lang: bool,
        run: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = gpui::Focusable::focus_handle(&self.state, cx);
        // In a Playwright project's scripts: Record at Cursor and Pick Locator.
        let spec = crate::playwright::tests::tests(cx).is_some_and(|t| t.read(cx).playwright)
            && crate::playwright::record::scriptable(&self.path);
        self.context.open(
            Some(target),
            at,
            window,
            cx,
            |e| &mut e.context,
            move |menu, window, cx| context_menu(menu, lang, run.as_deref(), spec, window, cx),
        );
    }
}

/// The editor's right-click menu: Run and Debug for what the caret is in (`run`, its name),
/// the code's own items, sending the selection to Claude Code, and the clipboard.
pub fn context_menu(
    menu: crate::components::PopupMenu,
    lang: bool,
    run: Option<&str>,
    spec: bool,
    window: &mut Window,
    cx: &mut Context<crate::components::PopupMenu>,
) -> crate::components::PopupMenu {
    use crate::components::{IconName as I, PopupMenu, action_item, submenu_item};
    use gpui_component::input as i;
    let menu = match run {
        Some(name) => menu
            .item(action_item(t!("editor-run", name = name.to_string()), I::Play, Box::new(crate::menus::RunContext)))
            .item(action_item(
                t!("editor-debug", name = name.to_string()),
                I::Bug,
                Box::new(crate::menus::DebugContext),
            ))
            .separator(),
        None => menu,
    };
    let menu = if spec {
        menu.item(action_item(ts!("cmd-record-at-cursor"), I::CircleDot, Box::new(crate::menus::RecordAtCursor)))
            .item(action_item(ts!("cmd-pick-locator"), I::Crosshair, Box::new(crate::menus::PickLocator)))
            .separator()
    } else {
        menu
    };
    let menu = if lang {
        let refactor = PopupMenu::build(window, cx, |m, _, _| {
            crate::components::styled(m)
                .item(action_item(ts!("cmd-rename-symbol"), I::TextCursorInput, Box::new(RenameSymbol)))
                .separator()
                .item(action_item(ts!("cmd-extract-method"), I::SquareFunction, Box::new(ExtractMethod)))
                .item(action_item(ts!("cmd-extract-variable"), I::Variable, Box::new(ExtractVariable)))
                .item(action_item(ts!("cmd-extract-constant"), I::Pi, Box::new(ExtractConstant)))
                .item(action_item(ts!("cmd-extract-field"), I::Box, Box::new(ExtractField)))
                .item(action_item(ts!("cmd-inline"), I::FoldVertical, Box::new(Inline)))
        });
        menu.item(action_item(ts!("cmd-go-to-definition"), I::SquareArrowOutUpRight, Box::new(i::GoToDefinition)))
            .item(action_item(ts!("cmd-show-context-actions"), I::Lightbulb, Box::new(ShowContextActions)))
            .item(submenu_item(ts!("menu-refactor"), I::Wrench, refactor))
            .separator()
    } else {
        menu
    };
    menu.item(action_item(ts!("cmd-send-selection-to-claude"), I::Sparkles, Box::new(SendToClaude)))
        .separator()
        .item(action_item(ts!("cmd-cut"), I::Scissors, Box::new(i::Cut)))
        .item(action_item(ts!("cmd-copy"), I::Copy, Box::new(i::Copy)))
        .item(action_item(ts!("cmd-paste"), I::ClipboardPaste, Box::new(i::Paste)))
        .separator()
        .item(action_item(ts!("cmd-select-all"), I::SquareDashedMousePointer, Box::new(i::SelectAll)))
}

/// Close an editor tab (`then` does the closing), asking first whether to save it when
/// it has unsaved changes.
/// The files of the tabs closed lately, the last at the end, for Reopen Closed Tab. A project
/// switch starts it again.
#[derive(Default)]
pub struct ClosedTabs(pub Vec<PathBuf>);

impl ClosedTabs {
    const KEEP: usize = 30;
}

impl gpui::Global for ClosedTabs {}

pub fn confirm_close(
    editor: Option<Entity<EditorPanel>>,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    // Once it closes, its file is the next for Reopen Closed Tab.
    let file = editor.as_ref().map(|e| e.read(cx)).filter(|e| e.untitled.is_none() && e.class_file.is_none());
    let file = file.map(|e| e.path.clone()).filter(|p| !p.as_os_str().is_empty());
    let then = move |window: &mut Window, cx: &mut App| {
        if let Some(file) = file {
            let closed = &mut cx.default_global::<ClosedTabs>().0;
            closed.retain(|p| *p != file);
            closed.push(file);
            let over = closed.len().saturating_sub(ClosedTabs::KEEP);
            closed.drain(..over);
        }
        then(window, cx)
    };
    let Some(editor) = editor.filter(|e| e.read(cx).dirty) else { return then(window, cx) };
    let name = editor.read(cx).tab_name();
    let answer = crate::dialogs::ask_to_save(vec![name.to_string()], window, cx);
    window
        .spawn(cx, async move |cx| {
            let Ok(answer) = answer.await else { return };
            let _ = cx.update(|window, cx| match answer {
                SaveAnswer::Save => {
                    let saved = editor.update(cx, |e, cx| e.save(cx));
                    window
                        .spawn(cx, async move |cx| {
                            if saved.await {
                                let _ = cx.update(then);
                            }
                        })
                        .detach();
                }
                SaveAnswer::DontSave => {
                    // Dropped, so leaving the tab does not autosave it.
                    editor.update(cx, |e, cx| e.discard(cx));
                    then(window, cx)
                }
            });
        })
        .detach();
}

#[cfg(test)]
mod scala_tests {
    #[test]
    fn scala_highlights_compile_with_names_the_theme_colors() {
        let scala = tree_sitter::Language::new(tree_sitter_scala::LANGUAGE);
        let q = tree_sitter::Query::new(&scala, &super::scala_highlights()).expect("the query compiles");
        for name in q.capture_names() {
            assert!(
                !["conditional", "repeat", "include", "exception", "method", "parameter", "float"]
                    .contains(&name.split('.').next().unwrap()),
                "{name} is renamed"
            );
        }
        assert_eq!(super::language_for(std::path::Path::new("/p/Web.scala")), "scala");
    }
}
