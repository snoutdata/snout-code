//! The language servers that run on Node, each started only when a file it serves opens, on
//! the Node the project asks for, and installed on first use into SnoutCode's data folder
//! with that Node's npm. Nothing here starts Java.
//!
//! - TypeScript and JavaScript through vtsls (MIT), a language server around `tsserver`: one
//!   per TypeScript project (the folder of the nearest `tsconfig.json`, `jsconfig.json` or
//!   `package.json`). It uses the project's own `node_modules/typescript` when there is one,
//!   else the TypeScript it carries.
//! - Angular through Angular's language server (MIT), one per Angular workspace (the folder
//!   of `angular.json`), in the release of the workspace's Angular major: its templates, and
//!   in its components the `templateUrl`s and inline templates. vtsls loads Angular's
//!   `tsserver` plugin there, so a component's references and renames reach its templates.
//! - Any other HTML file through vscode-html-language-server (vscode-langservers-extracted,
//!   MIT), one per project; it never asks to download Node.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{Context, Task, WeakEntity};
use gpui_component::input::Rope;
use lsp_types::{Diagnostic, Uri};
use serde_json::{Value, json};
use snout_host::{Cmd, Host};
use snout_lang::progress::Progress;
use snout_lang::{Client, ServerMessage};

use super::hub::{Doc, DocKind, HubEvent, LangHub, uri_key};
use super::node::{self, Node};
use crate::editor::EditorPanel;

/// The vtsls release SnoutCode installs.
pub const VTSLS_VERSION: &str = "0.3.0";

/// Where a TypeScript server is, for the status bar.
#[derive(Clone, Debug, PartialEq)]
pub enum TsStage {
    /// Finding the Node the project asks for.
    FindingNode,
    /// No Node fits: what the project asks for, for the message.
    NeedsNode(String),
    /// Installing vtsls (first use).
    Installing,
    Starting,
    Ready,
    Restarting,
    Failed(String),
}

impl TsStage {
    pub fn label(&self) -> String {
        match self {
            TsStage::FindingNode => ts!("editor-finding-node").into(),
            TsStage::NeedsNode(what) => t!("editor-needs-node", what = what.to_string()),
            TsStage::Installing => ts!("editor-installing-the-language-server").into(),
            TsStage::Starting => ts!("console-starting").into(),
            TsStage::Ready => ts!("model-ready").into(),
            TsStage::Restarting => ts!("editor-restarting").into(),
            TsStage::Failed(why) => why.clone(),
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self, TsStage::FindingNode | TsStage::Installing | TsStage::Starting | TsStage::Restarting)
    }
}

/// The bar asking to download the Node a TypeScript project needs, and how it goes.
#[derive(Clone)]
pub struct NodePrompt {
    pub root: PathBuf,
    pub wanted: node::Wanted,
    /// What the project asks for, as the bar says it (`22`, `20 or newer`).
    pub label: String,
    pub progress: Option<super::java::DownloadProgress>,
    pub error: Option<String>,
    /// Said no to, this session.
    pub dismissed: bool,
}

/// The language servers SnoutCode runs on Node. Each starts only when a file it serves
/// opens, and is installed on first use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flavor {
    /// vtsls: TypeScript and JavaScript files.
    Ts,
    /// The Angular language server: the templates of an Angular project, and its
    /// components' `templateUrl` and inline templates.
    Angular,
    /// vscode-html-language-server: an HTML file of any other project.
    Html,
    /// vscode-css-language-server: CSS, SCSS and Less files.
    Css,
}

impl Flavor {
    /// The tag of its log lines.
    pub fn tag(self) -> &'static str {
        match self {
            Flavor::Ts => "ts",
            Flavor::Angular => "angular",
            Flavor::Html => "html",
            Flavor::Css => "css",
        }
    }

    /// Its name in messages (a product name, never translated).
    pub fn name(self) -> &'static str {
        match self {
            Flavor::Ts => "TypeScript",
            Flavor::Angular => "Angular",
            Flavor::Html => "HTML",
            Flavor::Css => "CSS",
        }
    }

    /// The kind of document it serves.
    pub fn doc_kind(self) -> DocKind {
        match self {
            Flavor::Ts => DocKind::Ts,
            Flavor::Angular => DocKind::Ng,
            Flavor::Html => DocKind::Html,
            Flavor::Css => DocKind::Css,
        }
    }

    /// Its program, from the folder it is installed in.
    fn script(self) -> &'static str {
        match self {
            Flavor::Ts => "node_modules/@vtsls/language-server/bin/vtsls.js",
            Flavor::Angular => "node_modules/@angular/language-server/index.js",
            Flavor::Html => "node_modules/vscode-langservers-extracted/bin/vscode-html-language-server",
            Flavor::Css => "node_modules/vscode-langservers-extracted/bin/vscode-css-language-server",
        }
    }
}

/// One server on Node: a TypeScript server, an Angular one or an HTML one.
pub struct TsServer {
    pub flavor: Flavor,
    pub root: PathBuf,
    pub node: Option<Node>,
    pub(super) client: Option<Client>,
    pub stage: TsStage,
    pub progress: Progress,
    pub(super) initialized: bool,
    /// What the server published, by document URI.
    pub diagnostics: BTreeMap<String, Vec<Diagnostic>>,
    /// An Angular server is reading the project (its `angular/projectLoading…` notices).
    pub loading: bool,
    /// The Angular plugin a TypeScript server started with (the folder it is in), so that
    /// references and renames from a component reach its templates.
    pub(crate) plugin: Option<PathBuf>,
    crashes: u32,
    started: Instant,
    /// Bumped on each start, so messages of an earlier process are ignored.
    generation: u64,
    pub(super) stopped: bool,
    _tasks: Vec<Task<()>>,
}

impl TsServer {
    fn new(flavor: Flavor, root: &Path) -> Self {
        TsServer {
            flavor,
            root: root.to_owned(),
            node: None,
            client: None,
            stage: TsStage::FindingNode,
            progress: Progress::default(),
            initialized: false,
            diagnostics: BTreeMap::new(),
            loading: false,
            plugin: None,
            crashes: 0,
            started: Instant::now(),
            generation: next_generation(),
            stopped: false,
            _tasks: Vec::new(),
        }
    }

    /// "TypeScript: Ready", "Angular: Loading the project", "TypeScript: Needs Node 22" and
    /// the like.
    pub fn status(&self) -> String {
        let what = match (&self.stage, self.progress.current()) {
            (TsStage::Ready, _) if self.loading => ts!("editor-loading-the-project").into(),
            (TsStage::Ready, Some(work)) => work.label(),
            (stage, _) => stage.label(),
        };
        match self.flavor {
            Flavor::Ts => t!("editor-typescript", what = what.to_string()),
            Flavor::Angular => t!("editor-angular", what = what.to_string()),
            Flavor::Html => t!("editor-html", what = what.to_string()),
            Flavor::Css => t!("editor-css", what = what.to_string()),
        }
    }

    pub fn ready(&self) -> bool {
        self.initialized && self.client.is_some()
    }

    pub fn busy(&self) -> bool {
        self.stage.busy() || (self.stage == TsStage::Ready && (self.loading || self.progress.is_busy()))
    }

    pub fn pid(&self) -> Option<u32> {
        self.client.as_ref().map(Client::pid)
    }
}

fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A `file:` URI as SnoutCode writes it, however the server wrote it: vtsls writes Windows
/// paths as VS Code does (`file:///c%3A/Users/…`), the documents are kept by
/// `file:///C:/Users/…`.
pub fn canonical_uri(uri: &str) -> String {
    use std::str::FromStr as _;
    Uri::from_str(uri)
        .ok()
        .and_then(|u| snout_lang::uri::to_path(&u))
        .map_or_else(|| uri.to_owned(), |p| snout_lang::uri::from_path(&p).as_str().to_owned())
}

/// The language id a file goes to vtsls with, when it is one vtsls serves.
pub fn language_id(path: &Path) -> Option<&'static str> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "ts" | "mts" | "cts" => Some("typescript"),
        "tsx" => Some("typescriptreact"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "jsx" => Some("javascriptreact"),
        _ => None,
    }
}

/// An HTML file, which an Angular server or an HTML one serves.
pub fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// The language of a style sheet the CSS server reads: `css`, `scss` or `less`.
pub fn css_language_id(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "css" => Some("css"),
        "scss" => Some("scss"),
        "less" => Some("less"),
        _ => None,
    }
}

/// The TypeScript project `file` belongs to: the nearest folder above it with a
/// `tsconfig.json`, `jsconfig.json` or `package.json`, not above `stop` (the open project);
/// else `stop` itself when the file lies in it. Never inside `node_modules`.
pub fn project_root(host: &dyn Host, file: &Path, stop: Option<&Path>) -> Option<PathBuf> {
    if file.components().any(|c| c.as_os_str() == "node_modules") {
        return None;
    }
    let mut at = file.parent();
    while let Some(d) = at {
        if ["tsconfig.json", "jsconfig.json", "package.json"].iter().any(|n| host.is_file(&d.join(n))) {
            return Some(d.to_owned());
        }
        if stop.is_some_and(|s| s == d) {
            return Some(d.to_owned());
        }
        at = d.parent();
    }
    None
}

/// The Angular workspace `file` belongs to: the nearest folder above it, not above `stop`,
/// with an `angular.json`, or with a `package.json` that depends on `@angular/core` (an Nx
/// workspace). Never inside `node_modules`.
pub fn angular_root(host: &dyn Host, file: &Path, stop: Option<&Path>) -> Option<PathBuf> {
    if file.components().any(|c| c.as_os_str() == "node_modules") {
        return None;
    }
    let mut at = file.parent();
    while let Some(d) = at {
        if host.is_file(&d.join("angular.json"))
            || host.read_to_string(&d.join("package.json")).is_ok_and(|t| t.contains("\"@angular/core\""))
        {
            return Some(d.to_owned());
        }
        if stop.is_some_and(|s| s == d) {
            return None;
        }
        at = d.parent();
    }
    None
}

/// The Angular major version of the workspace at `root`: the installed `@angular/core`'s,
/// else the one its `package.json` asks for.
pub fn angular_major(host: &dyn Host, root: &Path) -> Option<u32> {
    let major = |v: &str| -> Option<u32> {
        let digits: String =
            v.trim_start_matches(|c: char| !c.is_ascii_digit()).chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let installed = host.read_to_string(&root.join("node_modules/@angular/core/package.json")).ok().and_then(|t| {
        let v: Value = serde_json::from_str(&t).ok()?;
        major(v.get("version")?.as_str()?)
    });
    installed.or_else(|| {
        let v: Value = serde_json::from_str(&host.read_to_string(&root.join("package.json")).ok()?).ok()?;
        ["dependencies", "devDependencies"]
            .iter()
            .find_map(|k| v.get(k)?.get("@angular/core")?.as_str().and_then(major))
    })
}

/// Where vtsls is installed on a host.
pub fn server_dir(info: &snout_host::HostInfo) -> PathBuf {
    node::downloads_dir(info).with_file_name("vtsls").join(VTSLS_VERSION)
}

/// The vscode-langservers-extracted release SnoutCode installs for HTML and CSS (one
/// package holds both servers, so one install serves them).
pub const HTML_SERVER_VERSION: &str = "4.10.0";

/// Where a flavor's server is installed: `version` is the Angular major (or `latest`).
fn install_dir(base: Option<&Path>, info: &snout_host::HostInfo, flavor: Flavor, version: &str) -> PathBuf {
    match (flavor, base) {
        (Flavor::Ts, Some(b)) => b.to_owned(),
        (Flavor::Ts, None) => server_dir(info),
        (_, Some(b)) => b.join(version),
        (Flavor::Angular, None) => node::downloads_dir(info).with_file_name("angular-language-server").join(version),
        (Flavor::Html | Flavor::Css, None) => {
            node::downloads_dir(info).with_file_name("html-language-server").join(version)
        }
    }
}

/// vtsls's program in `dir`, once it is installed there.
pub fn server_script(host: &dyn Host, dir: &Path) -> Option<PathBuf> {
    flavor_script(host, Flavor::Ts, dir)
}

fn flavor_script(host: &dyn Host, flavor: Flavor, dir: &Path) -> Option<PathBuf> {
    let script = dir.join(flavor.script());
    host.is_file(&script).then_some(script)
}

/// npm's own program beside `node` (`lib/node_modules/npm/bin/npm-cli.js`), run with that
/// Node, so neither a shell nor `PATH` decides which npm it is.
pub fn npm_cli(host: &dyn Host, node: &Node) -> Option<PathBuf> {
    let bin = node.bin_dir();
    let prefix = bin.parent().unwrap_or(bin);
    [prefix.join("lib/node_modules/npm/bin/npm-cli.js"), bin.join("node_modules/npm/bin/npm-cli.js")]
        .into_iter()
        .find(|p| host.is_file(p))
}

/// `PATH` with `node`'s folder first, for the programs a Node program starts.
pub fn path_with(host: &dyn Host, node: &Node) -> String {
    let sep = if host.info().is_windows() { ";" } else { ":" };
    let rest = host.info().var("PATH").unwrap_or_default();
    format!("{}{sep}{rest}", node.bin_dir().display())
}

/// Install vtsls into `dir` with `node`'s npm; its program.
pub fn install_server(host: &dyn Host, node: &Node, dir: &Path) -> anyhow::Result<PathBuf> {
    install(host, node, dir, Flavor::Ts, &format!("@vtsls/language-server@{VTSLS_VERSION}"))
}

/// Install `package` into `dir` with `node`'s npm; the flavor's program.
fn install(host: &dyn Host, node: &Node, dir: &Path, flavor: Flavor, package: &str) -> anyhow::Result<PathBuf> {
    let npm = npm_cli(host, node).ok_or_else(|| anyhow::anyhow!("no npm beside {}", node.bin.display()))?;
    host.create_dir_all(dir)?;
    let cmd = Cmd::new(&node.bin)
        .arg(&npm)
        .args(["install", "--prefix"])
        .arg(dir)
        .args(["--no-audit", "--no-fund", "--no-save", "--loglevel=error", package])
        .cwd(dir)
        .env("PATH", path_with(host, node));
    let out = host.run(&cmd, None)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("npm install {package} failed: {}", err.trim());
    }
    flavor_script(host, flavor, dir)
        .ok_or_else(|| anyhow::anyhow!("npm installed {package}, but its program is missing"))
}

/// The command that runs vtsls for the project at `root`.
pub fn server_command(host: &dyn Host, node: &Node, script: &Path, root: &Path) -> Cmd {
    Cmd::new(&node.bin).arg(script).arg("--stdio").cwd(root).env("PATH", path_with(host, node))
}

/// The command that runs the Angular server for the workspace at `root`. It finds
/// TypeScript and Angular's language service in these folders, the workspace's first: so
/// it reads the project with the TypeScript the project builds with.
pub fn angular_command(host: &dyn Host, node: &Node, script: &Path, root: &Path, install: &Path, vtsls: &Path) -> Cmd {
    let join = |dirs: &[&Path]| dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(",");
    Cmd::new(&node.bin)
        .arg(script)
        .arg("--stdio")
        .arg("--tsProbeLocations")
        .arg(join(&[root, vtsls, install]))
        .arg("--ngProbeLocations")
        .arg(join(&[root, install]))
        .cwd(root)
        .env("PATH", path_with(host, node))
}

/// The folder Angular's TypeScript plugin (`@angular/language-service`) can be loaded
/// from, beside an installed Angular server: vtsls hands it to `tsserver`.
fn angular_plugin_dir(host: &dyn Host, install: &Path) -> Option<PathBuf> {
    host.is_file(&install.join("node_modules/@angular/language-service/package.json")).then(|| install.to_owned())
}

/// vtsls's settings, by section, as `workspace/configuration` asks for them; with the
/// folder of Angular's plugin in an Angular project.
fn settings_with(plugin: Option<&Path>) -> Value {
    let language = json!({
        "suggest": { "completeFunctionCalls": false, "autoImports": true },
        "inlayHints": { "parameterNames": { "enabled": "literals" } },
        "updateImportsOnFileMove": { "enabled": "always" },
        "workspaceSymbols": { "scope": "allOpenProjects", "excludeLibrarySymbols": true },
        "preferences": { "importModuleSpecifier": "shortest", "quoteStyle": "auto" },
        "format": { "enable": true }
    });
    let mut vtsls = json!({
        "autoUseWorkspaceTsdk": true,
        "enableMoveToFileCodeAction": true
    });
    if let Some(dir) = plugin {
        vtsls["tsserver"] = json!({ "globalPlugins": [{
            "name": "@angular/language-service",
            "location": dir,
            "enableForWorkspaceTypeScriptVersions": true,
            "languages": ["typescript"]
        }] });
    }
    json!({ "typescript": language, "javascript": language, "vtsls": vtsls })
}

/// The HTML server's settings, by section.
fn html_settings() -> Value {
    json!({
        "html": {
            "format": { "enable": true, "wrapLineLength": 120 },
            "suggest": { "html5": true },
            "validate": { "scripts": true, "styles": true },
            "hover": { "documentation": true, "references": true },
            "autoClosingTags": true
        },
        "css": { "validate": true },
        "javascript": { "validate": { "enable": true } }
    })
}

/// The CSS server's settings, by section. Tailwind's `@apply` and `@tailwind` and the
/// like are not CSS's own: they are no problem.
fn css_settings() -> Value {
    let language = json!({
        "validate": true,
        "lint": { "unknownAtRules": "ignore" },
        "completion": { "triggerPropertyValueCompletion": true, "completePropertyWithSemicolon": true },
        "hover": { "documentation": true, "references": true }
    });
    json!({ "css": language, "scss": language, "less": language })
}

/// A flavor's settings, by section.
fn flavor_settings(flavor: Flavor, plugin: Option<&Path>) -> Value {
    match flavor {
        Flavor::Ts => settings_with(plugin),
        Flavor::Angular => json!({}),
        Flavor::Html => html_settings(),
        Flavor::Css => css_settings(),
    }
}

/// `initialize` for vtsls. Like jdtls, it exits when the process it is given (`pid`, the
/// program serving the host) stops running.
#[cfg(test)]
pub(crate) fn initialize_params(root: &Path, pid: u32) -> Value {
    flavor_initialize(Flavor::Ts, root, pid, None)
}

fn flavor_initialize(flavor: Flavor, root: &Path, pid: u32, plugin: Option<&Path>) -> Value {
    let uri = snout_lang::uri::from_path(root);
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let options = match flavor {
        Flavor::Ts => settings_with(plugin),
        Flavor::Angular => json!({}),
        Flavor::Html => json!({
            "provideFormatter": true,
            "embeddedLanguages": { "css": true, "javascript": true },
            "configurationSection": ["html", "css", "javascript"]
        }),
        Flavor::Css => json!({ "provideFormatter": true }),
    };
    json!({
        "processId": pid,
        "clientInfo": { "name": "SnoutCode" },
        "rootUri": uri.as_str(),
        "rootPath": root,
        "workspaceFolders": [{ "uri": uri.as_str(), "name": name }],
        "capabilities": snout_lang::client_capabilities(),
        "initializationOptions": options
    })
}

/// A message about a flavor's server: TypeScript keeps its own words, the others name
/// themselves.
fn install_failed(flavor: Flavor, why: String) -> String {
    match flavor {
        Flavor::Ts => t!("editor-ts-install-failed", why = why),
        f => t!("editor-language-server-install-failed", name = f.name().to_string(), why = why),
    }
}

fn did_not_start(flavor: Flavor, e: String) -> String {
    match flavor {
        Flavor::Ts => t!("editor-the-typescript-language-server-did-not-start", e = e),
        f => t!("editor-language-server-did-not-start", name = f.name().to_string(), e = e),
    }
}

fn failed(flavor: Flavor, e: String) -> String {
    match flavor {
        Flavor::Ts => t!("editor-the-typescript-language-server-failed", e = e),
        f => t!("editor-language-server-failed", name = f.name().to_string(), e = e),
    }
}

fn keeps_stopping(flavor: Flavor) -> String {
    match flavor {
        Flavor::Ts => ts!("editor-the-typescript-language-server-keeps-stopping").into(),
        f => t!("editor-language-server-keeps-stopping", name = f.name().to_string()),
    }
}

/// Requests a component's file asks the Angular server when its TypeScript server has no
/// answer: a `templateUrl`, an inline template.
pub(crate) fn angular_fallback(method: &str) -> bool {
    matches!(
        method,
        "textDocument/definition"
            | "textDocument/typeDefinition"
            | "textDocument/hover"
            | "textDocument/references"
            | "textDocument/completion"
    )
}

/// An answer that says nothing: `null`, an empty list, an empty completion list.
pub(crate) fn empty_answer(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.get("items").is_some_and(|i| i.as_array().is_some_and(Vec::is_empty)),
        _ => false,
    }
}

impl LangHub {
    /// A flavor's servers, by folder.
    pub(super) fn node_servers(&self, flavor: Flavor) -> &HashMap<PathBuf, TsServer> {
        match flavor {
            Flavor::Ts => &self.ts,
            Flavor::Angular => &self.ng,
            Flavor::Html => &self.html,
            Flavor::Css => &self.css,
        }
    }

    fn node_servers_mut(&mut self, flavor: Flavor) -> &mut HashMap<PathBuf, TsServer> {
        match flavor {
            Flavor::Ts => &mut self.ts,
            Flavor::Angular => &mut self.ng,
            Flavor::Html => &mut self.html,
            Flavor::Css => &mut self.css,
        }
    }

    /// Every server on Node.
    pub(super) fn all_node_servers(&self) -> impl Iterator<Item = &TsServer> {
        self.ts.values().chain(self.ng.values()).chain(self.html.values()).chain(self.css.values())
    }

    /// Where a flavor is installed, when not SnoutCode's data folder (tests).
    fn install_base(&self, flavor: Flavor) -> Option<PathBuf> {
        match flavor {
            Flavor::Ts => self.ts_install_dir.clone(),
            Flavor::Angular => self.ng_install_dir.clone(),
            // One package holds the HTML and the CSS servers.
            Flavor::Html | Flavor::Css => self.html_install_dir.clone(),
        }
    }

    /// The TypeScript server of `root`, once it answers requests.
    pub fn ts_client(&self, root: &Path) -> Option<Client> {
        self.node_client(Flavor::Ts, root)
    }

    /// A flavor's server of `root`, once it answers requests.
    pub fn node_client(&self, flavor: Flavor, root: &Path) -> Option<Client> {
        self.node_servers(flavor).get(root).filter(|s| s.ready()).and_then(|s| s.client.clone())
    }

    /// The Node a server of `path`'s project runs on: the one that project asked for.
    pub fn node_near(&self, path: &Path) -> Option<PathBuf> {
        self.all_node_servers()
            .filter(|s| path.starts_with(&s.root))
            .filter_map(|s| s.node.as_ref().map(|n| (s.root.as_os_str().len(), n.bin.clone())))
            .max_by_key(|(len, _)| *len)
            .map(|(_, bin)| bin)
    }

    /// `method` asked of each TypeScript server that runs.
    pub fn ts_requests(
        &self,
        method: &str,
        params: &Value,
    ) -> Vec<futures::future::BoxFuture<'static, anyhow::Result<Value>>> {
        use futures::FutureExt as _;
        self.ts
            .values()
            .filter(|s| s.ready())
            .filter_map(|s| s.client.clone())
            .map(|c| {
                let call = c.request_raw(method, params.clone());
                let method = method.to_owned();
                async move { call.await.map_err(|e| anyhow::anyhow!("{method}: {e}")) }.boxed()
            })
            .collect()
    }

    /// What the servers on Node published for `key`, together: a component's file has its
    /// TypeScript server's and its Angular server's.
    /// One error both report (vtsls through Angular's plugin, and the Angular server) shows
    /// once.
    pub(super) fn node_diagnostics(&self, key: &str) -> Vec<Diagnostic> {
        let mut out: Vec<Diagnostic> = Vec::new();
        for d in self.all_node_servers().filter_map(|s| s.diagnostics.get(key)).flatten() {
            if !out.iter().any(|o| o.range == d.range && o.message == d.message) {
                out.push(d.clone());
            }
        }
        out
    }

    /// An editor shows the TypeScript or JavaScript file `path` of the project at `root`:
    /// tell its server (starting it), and the Angular server of `angular`, the Angular
    /// workspace it lies in, if any. Returns the document's URI and project, for the
    /// editor's providers.
    pub fn open_ts_doc(
        &mut self,
        editor: &WeakEntity<EditorPanel>,
        path: &Path,
        root: &Path,
        angular: Option<&Path>,
        text: Rope,
        cx: &mut Context<Self>,
    ) -> Option<(Uri, PathBuf, Vec<Diagnostic>)> {
        let language = language_id(path)?;
        let fresh = !self.docs.contains_key(&uri_key(&snout_lang::uri::from_path(path)));
        let opened = self.open_node_doc(Flavor::Ts, editor, path, root, language, text.clone(), cx)?;
        if fresh && let Some(ng) = angular {
            self.ensure_node_server(Flavor::Angular, ng, cx);
            if let Some(client) = self.node_client(Flavor::Angular, ng) {
                client.notify_raw(
                    "textDocument/didOpen",
                    json!({ "textDocument": { "uri": opened.0.as_str(), "languageId": language, "version": 1, "text": text.to_string() } }),
                );
            }
            if let Some(doc) = self.docs.get_mut(&uri_key(&opened.0)) {
                doc.ng = Some(ng.to_owned());
            }
        }
        Some(opened)
    }

    /// An editor shows the HTML file `path`: an Angular workspace's template goes to its
    /// Angular server (`angular`), any other to the HTML server of `root`.
    pub fn open_html_doc(
        &mut self,
        editor: &WeakEntity<EditorPanel>,
        path: &Path,
        root: &Path,
        angular: Option<&Path>,
        text: Rope,
        cx: &mut Context<Self>,
    ) -> Option<(Uri, PathBuf, Vec<Diagnostic>)> {
        match angular {
            Some(ng) => self.open_node_doc(Flavor::Angular, editor, path, ng, "html", text, cx),
            None => self.open_node_doc(Flavor::Html, editor, path, root, "html", text, cx),
        }
    }

    /// An editor shows the style sheet `path` (CSS, SCSS or Less): it goes to the CSS server
    /// of `root`.
    pub fn open_css_doc(
        &mut self,
        editor: &WeakEntity<EditorPanel>,
        path: &Path,
        root: &Path,
        text: Rope,
        cx: &mut Context<Self>,
    ) -> Option<(Uri, PathBuf, Vec<Diagnostic>)> {
        let language = css_language_id(path)?;
        self.open_node_doc(Flavor::Css, editor, path, root, language, text, cx)
    }

    /// Open `path` on a flavor's server of `root` (starting it).
    #[allow(clippy::too_many_arguments)]
    fn open_node_doc(
        &mut self,
        flavor: Flavor,
        editor: &WeakEntity<EditorPanel>,
        path: &Path,
        root: &Path,
        language: &'static str,
        text: Rope,
        cx: &mut Context<Self>,
    ) -> Option<(Uri, PathBuf, Vec<Diagnostic>)> {
        let uri = snout_lang::uri::from_path(path);
        let key = uri_key(&uri);
        if let Some(doc) = self.docs.get_mut(&key) {
            doc.editors.retain(|e| e.upgrade().is_some());
            if !doc.editors.iter().any(|e| e.entity_id() == editor.entity_id()) {
                doc.editors.push(editor.clone());
            }
            let root = doc.root.clone();
            return Some((uri, root, self.node_diagnostics(&key)));
        }
        self.ensure_node_server(flavor, root, cx);
        if let Some(client) = self.node_client(flavor, root) {
            client.notify_raw(
                "textDocument/didOpen",
                json!({ "textDocument": { "uri": uri.as_str(), "languageId": language, "version": 1, "text": text.to_string() } }),
            );
        }
        self.docs.insert(
            key,
            Doc {
                root: root.to_owned(),
                uri: uri.clone(),
                text,
                version: 1,
                editors: vec![editor.clone()],
                virtual_doc: false,
                language,
                kind: flavor.doc_kind(),
                ng: None,
            },
        );
        Some((uri, root.to_owned(), Vec::new()))
    }

    /// Start the TypeScript server of the project at `root` unless it runs.
    pub fn ensure_ts_server(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.ensure_node_server(Flavor::Ts, root, cx);
    }

    /// Start a flavor's server of `root` unless it runs.
    pub fn ensure_node_server(&mut self, flavor: Flavor, root: &Path, cx: &mut Context<Self>) {
        if !self.enabled || self.node_servers(flavor).contains_key(root) {
            return;
        }
        let server = TsServer::new(flavor, root);
        let generation = server.generation;
        self.node_servers_mut(flavor).insert(root.to_owned(), server);
        let (host, root_buf) = (self.host.clone(), root.to_owned());
        let project = self.model.read(cx).project_root();
        let look = cx.background_executor().spawn(async move {
            let wanted = node::wanted(&*host, &root_buf, project.as_deref());
            let all = node::discover(&*host);
            match node::choose(&wanted, &all) {
                Some(n) => Ok(n.clone()),
                None => Err(wanted),
            }
        });
        let root_buf = root.to_owned();
        cx.spawn(async move |this, cx| {
            let found = look.await;
            let _ = this.update(cx, |this, cx| this.node_found(flavor, &root_buf, generation, found, cx));
        })
        .detach();
        cx.emit(HubEvent::Changed);
        cx.notify();
    }

    fn node_found(
        &mut self,
        flavor: Flavor,
        root: &Path,
        generation: u64,
        found: Result<Node, node::Wanted>,
        cx: &mut Context<Self>,
    ) {
        let Some(server) =
            self.node_servers_mut(flavor).get_mut(root).filter(|s| s.generation == generation && !s.stopped)
        else {
            return;
        };
        match found {
            Ok(n) => {
                eprintln!("[{}] {} uses Node {} ({})", flavor.tag(), root.display(), n.version, n.bin.display());
                server.node = Some(n);
                self.node_spawn(flavor, root, cx);
            }
            Err(wanted) => {
                let what = wanted_label(&wanted);
                eprintln!("[{}] no Node fits {} (asks for {what:?})", flavor.tag(), root.display());
                server.stage = TsStage::NeedsNode(what.clone());
                // An HTML or a CSS file of a project without Node waits quietly: it is no
                // reason to download one.
                if !matches!(flavor, Flavor::Html | Flavor::Css) {
                    self.ask_for_node(root, wanted, what);
                }
            }
        }
        cx.emit(HubEvent::Changed);
        cx.notify();
    }

    /// The Node bar, offering the Node `wanted` (`what`, as said) for `root`, unless it was
    /// said no to or is downloading.
    fn ask_for_node(&mut self, root: &Path, wanted: node::Wanted, what: String) {
        if self.node_prompt.as_ref().is_some_and(|p| p.dismissed || p.progress.is_some()) {
            return;
        }
        let label = if what.is_empty() { node::LTS_MAJOR.to_string() } else { what };
        self.node_prompt =
            Some(NodePrompt { root: root.to_owned(), wanted, label, progress: None, error: None, dismissed: false });
    }

    /// A run of the package at `dir` could not start: when no Node fits it, the Node bar
    /// offers one, as the run's message says, with no file of it open, and even after Not now.
    pub fn offer_node(&mut self, dir: &Path, cx: &mut Context<Self>) {
        let (host, dir) = (self.host.clone(), dir.to_owned());
        let project = self.model.read(cx).project_root();
        let look = cx.background_executor().spawn(async move {
            let wanted = node::wanted(&*host, &dir, project.as_deref());
            let missing = node::choose(&wanted, &node::discover(&*host)).is_none();
            (dir, missing.then_some(wanted))
        });
        cx.spawn(async move |this, cx| {
            let (dir, wanted) = look.await;
            let Some(wanted) = wanted else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.node_prompt.as_mut() {
                    p.dismissed = false;
                }
                let what = wanted_label(&wanted);
                this.ask_for_node(&dir, wanted, what);
                cx.emit(HubEvent::Changed);
                cx.notify();
            });
        })
        .detach();
    }

    /// Start a flavor's server for `root` on its Node, installing it first if needed.
    fn node_spawn(&mut self, flavor: Flavor, root: &Path, cx: &mut Context<Self>) {
        let base = self.install_base(flavor);
        let ng_base = self.install_base(Flavor::Angular);
        let vtsls_base = self.install_base(Flavor::Ts);
        let host = self.host.clone();
        let Some(server) = self.node_servers_mut(flavor).get_mut(root) else { return };
        let Some(node) = server.node.clone() else { return };
        server.generation = next_generation();
        let generation = server.generation;
        // The Angular server of the workspace's major, which reads its templates as its
        // compiler does; any release, when none has that major.
        let major = (flavor == Flavor::Angular).then(|| angular_major(&*host, root)).flatten().map(|m| m.to_string());
        let first = install_dir(base.as_deref(), host.info(), flavor, major.as_deref().unwrap_or("latest"));
        let installed = flavor_script(&*host, flavor, &first).is_some()
            || (major.is_some()
                && flavor_script(&*host, flavor, &install_dir(base.as_deref(), host.info(), flavor, "latest"))
                    .is_some()
                && !host.is_dir(&first));
        let Some(server) = self.node_servers_mut(flavor).get_mut(root) else { return };
        server.stage = if installed { TsStage::Starting } else { TsStage::Installing };
        let root_buf = root.to_owned();
        let start = cx.background_executor().spawn(async move {
            let info = host.info();
            let (version, package) = match flavor {
                Flavor::Ts => (VTSLS_VERSION.to_owned(), format!("@vtsls/language-server@{VTSLS_VERSION}")),
                Flavor::Html | Flavor::Css => {
                    (HTML_SERVER_VERSION.to_owned(), format!("vscode-langservers-extracted@{HTML_SERVER_VERSION}"))
                }
                Flavor::Angular => match &major {
                    Some(m) => (m.clone(), format!("@angular/language-server@{m}")),
                    None => ("latest".to_owned(), "@angular/language-server".to_owned()),
                },
            };
            let mut dir = install_dir(base.as_deref(), info, flavor, &version);
            let latest = install_dir(base.as_deref(), info, flavor, "latest");
            let script = match flavor_script(&*host, flavor, &dir) {
                Some(s) => s,
                // The major's release could not be installed before: the latest was.
                None if major.is_some() && host.is_dir(&dir) && flavor_script(&*host, flavor, &latest).is_some() => {
                    dir = latest.clone();
                    flavor_script(&*host, flavor, &latest).expect("checked")
                }
                None => match install(&*host, &node, &dir, flavor, &package) {
                    Ok(s) => s,
                    Err(e) if flavor == Flavor::Angular && major.is_some() => {
                        eprintln!("[angular] {e:#}; trying the latest release");
                        dir = latest;
                        match flavor_script(&*host, flavor, &dir) {
                            Some(s) => s,
                            None => install(&*host, &node, &dir, flavor, "@angular/language-server")
                                .map_err(|e| install_failed(flavor, format!("{e:#}")))?,
                        }
                    }
                    Err(e) => return Err(install_failed(flavor, format!("{e:#}"))),
                },
            };
            let mut plugin = None;
            let command = match flavor {
                Flavor::Ts => {
                    // In an Angular workspace, tsserver loads Angular's plugin from the
                    // installed Angular server, so a component's references reach its
                    // templates.
                    plugin = angular_root(&*host, &root_buf.join("_"), None).and_then(|ng| {
                        let m = angular_major(&*host, &ng).map_or_else(|| "latest".to_owned(), |m| m.to_string());
                        let at = install_dir(ng_base.as_deref(), info, Flavor::Angular, &m);
                        angular_plugin_dir(&*host, &at).or_else(|| {
                            angular_plugin_dir(
                                &*host,
                                &install_dir(ng_base.as_deref(), info, Flavor::Angular, "latest"),
                            )
                        })
                    });
                    server_command(&*host, &node, &script, &root_buf)
                }
                Flavor::Angular => {
                    let vtsls = install_dir(vtsls_base.as_deref(), info, Flavor::Ts, VTSLS_VERSION);
                    angular_command(&*host, &node, &script, &root_buf, &dir, &vtsls)
                }
                Flavor::Html | Flavor::Css => server_command(&*host, &node, &script, &root_buf),
            };
            Client::spawn(&*host, &command).map(|c| (c, plugin)).map_err(|e| did_not_start(flavor, e.to_string()))
        });
        let root_buf = root.to_owned();
        cx.spawn(async move |this, cx| {
            let started = start.await;
            let _ = this.update(cx, |this, cx| {
                this.node_started(flavor, &root_buf, generation, started, cx);
                cx.emit(HubEvent::Changed);
                cx.notify();
            });
        })
        .detach();
    }

    fn node_started(
        &mut self,
        flavor: Flavor,
        root: &Path,
        generation: u64,
        started: Result<((Client, snout_lang::Messages), Option<PathBuf>), String>,
        cx: &mut Context<Self>,
    ) {
        let pid = self.host.info().pid;
        let Some(server) = self
            .node_servers_mut(flavor)
            .get_mut(root)
            .filter(|s| s.generation == generation && s.client.is_none() && !s.stopped)
        else {
            return;
        };
        let ((client, events), plugin) = match started {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[{}] {e}", flavor.tag());
                server.stage = TsStage::Failed(e);
                return;
            }
        };
        eprintln!(
            "[{}] started the {} server for {} (pid {}){}",
            flavor.tag(),
            flavor.name(),
            root.display(),
            client.pid(),
            if plugin.is_some() { ", with Angular's plugin" } else { "" }
        );
        // The settings it asks for (`workspace/configuration`), answered as it reads.
        client.set_settings(flavor_settings(flavor, plugin.as_deref()));
        server.client = Some(client.clone());
        server.stage = TsStage::Starting;
        server.initialized = false;
        server.loading = false;
        server.plugin = plugin.clone();
        server.started = Instant::now();
        server.diagnostics.clear();
        server.progress.clear();
        let root_buf = root.to_owned();
        let listen = cx.spawn(async move |this, cx| {
            while let Ok(message) = events.recv().await {
                if this.update(cx, |this, cx| this.node_on_message(flavor, &root_buf, generation, message, cx)).is_err()
                {
                    return;
                }
            }
        });
        let init = client.request_raw("initialize", flavor_initialize(flavor, root, pid, plugin.as_deref()));
        let root_buf = root.to_owned();
        let initialize = cx.spawn(async move |this, cx| {
            let result = init.await;
            let _ = this.update(cx, |this, cx| {
                let Some(server) =
                    this.node_servers_mut(flavor).get_mut(&root_buf).filter(|s| s.generation == generation)
                else {
                    return;
                };
                let Some(client) = server.client.clone() else { return };
                if let Err(e) = result {
                    eprintln!("[{}] initialize failed: {e}", flavor.tag());
                    server.stage = TsStage::Failed(failed(flavor, e.to_string()));
                    cx.notify();
                    return;
                }
                let plugin = server.plugin.clone();
                client.notify_raw("initialized", json!({}));
                client.notify_raw(
                    "workspace/didChangeConfiguration",
                    json!({ "settings": flavor_settings(flavor, plugin.as_deref()) }),
                );
                server.initialized = true;
                server.stage = TsStage::Ready;
                let kind = flavor.doc_kind();
                for doc in this.docs.values_mut() {
                    let mirrored = flavor == Flavor::Angular && doc.ng.as_deref() == Some(root_buf.as_path());
                    if !(doc.kind == kind && doc.root == root_buf) && !mirrored {
                        continue;
                    }
                    if !mirrored {
                        doc.version = 1;
                    }
                    client.notify_raw(
                        "textDocument/didOpen",
                        json!({ "textDocument": {
                            "uri": doc.uri.as_str(), "languageId": doc.language, "version": doc.version,
                            "text": doc.text.to_string()
                        } }),
                    );
                }
                // A TypeScript server of this workspace that started before Angular's plugin
                // was installed: start it again, with the plugin.
                if flavor == Flavor::Angular {
                    let stale: Vec<PathBuf> = this
                        .ts
                        .values()
                        .filter(|s| s.plugin.is_none() && s.client.is_some())
                        .filter(|s| s.root.starts_with(&root_buf) || root_buf.starts_with(&s.root))
                        .map(|s| s.root.clone())
                        .collect();
                    for r in stale {
                        eprintln!("[ts] restarting {} with Angular's plugin", r.display());
                        this.restart_ts(&r, cx);
                    }
                }
                cx.emit(HubEvent::Changed);
                cx.notify();
            });
        });
        server._tasks = vec![listen, initialize];
    }

    fn node_on_message(
        &mut self,
        flavor: Flavor,
        root: &Path,
        generation: u64,
        message: ServerMessage,
        cx: &mut Context<Self>,
    ) {
        if !self.node_servers(flavor).get(root).is_some_and(|s| s.generation == generation) {
            return;
        }
        match message {
            ServerMessage::Stderr(line) => eprintln!("[{}] {line}", flavor.tag()),
            ServerMessage::Notification { method, params } => {
                self.node_on_notification(flavor, root, &method, params, cx)
            }
            ServerMessage::Request { id, method, params } => {
                self.node_on_request(flavor, root, id, &method, params, cx)
            }
            ServerMessage::Exited(code) => self.node_on_exit(flavor, root, code, cx),
        }
    }

    fn node_on_notification(
        &mut self,
        flavor: Flavor,
        root: &Path,
        method: &str,
        params: Value,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.node_servers_mut(flavor).get_mut(root) else { return };
        match method {
            "textDocument/publishDiagnostics" => {
                let Some(uri) = params.get("uri").and_then(Value::as_str).map(canonical_uri) else { return };
                let list: Vec<Diagnostic> =
                    serde_json::from_value(params.get("diagnostics").cloned().unwrap_or_default()).unwrap_or_default();
                if list.is_empty() {
                    server.diagnostics.remove(&uri);
                } else {
                    server.diagnostics.insert(uri.clone(), list);
                }
                let all = self.node_diagnostics(&uri);
                if let Some(doc) = self.docs.get(&uri) {
                    for editor in doc.editors.iter().filter_map(|e| e.upgrade()) {
                        let all = all.clone();
                        editor.update(cx, |e, cx| e.set_diagnostics(all, cx));
                    }
                }
                cx.emit(HubEvent::Changed);
                cx.notify();
            }
            "$/progress" => {
                if let Ok(p) = serde_json::from_value(params)
                    && server.progress.apply(p)
                {
                    cx.notify();
                }
            }
            "angular/projectLoadingStart" => {
                server.loading = true;
                cx.emit(HubEvent::Changed);
                cx.notify();
            }
            "angular/projectLoadingFinish" => {
                server.loading = false;
                cx.emit(HubEvent::Changed);
                cx.notify();
            }
            _ => {}
        }
    }

    fn node_on_request(
        &mut self,
        flavor: Flavor,
        root: &Path,
        id: Value,
        method: &str,
        params: Value,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.node_servers(flavor).get(root) else { return };
        let Some(client) = server.client.clone() else { return };
        match method {
            "workspace/applyEdit" => match serde_json::from_value::<lsp_types::WorkspaceEdit>(params["edit"].clone()) {
                Ok(edit) => {
                    cx.emit(HubEvent::ApplyEdit { edit, reply: Some((flavor.doc_kind(), root.to_owned(), id)) })
                }
                Err(e) => client.respond(id, Ok(json!({ "applied": false, "failureReason": e.to_string() }))),
            },
            "window/workDoneProgress/create" => {}
            _ => client.respond(id, Ok(Value::Null)),
        }
    }

    fn node_on_exit(&mut self, flavor: Flavor, root: &Path, code: Option<i32>, cx: &mut Context<Self>) {
        let Some(server) = self.node_servers_mut(flavor).get_mut(root) else { return };
        eprintln!("[{}] the {} server for {} exited ({code:?})", flavor.tag(), flavor.name(), root.display());
        if server.stopped {
            return;
        }
        server.client = None;
        server.initialized = false;
        server.loading = false;
        server.progress.clear();
        server.diagnostics.clear();
        if server.started.elapsed() > Duration::from_secs(300) {
            server.crashes = 0;
        }
        server.crashes += 1;
        if server.crashes > 5 {
            server.stage = TsStage::Failed(keeps_stopping(flavor));
        } else {
            server.stage = TsStage::Restarting;
            let delay = Duration::from_millis(200) * (1 << server.crashes.min(6));
            let root = root.to_owned();
            server._tasks.push(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |this, cx| {
                    if this.node_servers(flavor).get(&root).is_some_and(|s| s.stage == TsStage::Restarting) {
                        this.node_spawn(flavor, &root, cx);
                        cx.notify();
                    }
                });
            }));
        }
        self.refresh_node_diagnostics(cx);
        cx.emit(HubEvent::Changed);
        cx.notify();
    }

    /// Show every open document of the servers on Node what they say now.
    fn refresh_node_diagnostics(&self, cx: &mut Context<Self>) {
        for (key, doc) in
            self.docs.iter().filter(|(_, d)| matches!(d.kind, DocKind::Ts | DocKind::Ng | DocKind::Html | DocKind::Css))
        {
            let all = self.node_diagnostics(key);
            for editor in doc.editors.iter().filter_map(|e| e.upgrade()) {
                let all = all.clone();
                editor.update(cx, |e, cx| e.set_diagnostics(all, cx));
            }
        }
    }

    /// Download the Node the bar offers, then start the servers that waited for it.
    pub fn download_node(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.node_prompt.as_mut() else { return };
        if prompt.progress.is_some() {
            return;
        }
        let progress = super::java::DownloadProgress::default();
        prompt.progress = Some(progress.clone());
        prompt.error = None;
        let (host, wanted) = (self.host.clone(), prompt.wanted.clone());
        let dir = node::downloads_dir(host.info());
        let watch = progress.clone();
        let fetch = cx.background_executor().spawn(async move { node::download(&*host, &wanted, &dir, &watch) });
        cx.spawn(async move |this, cx| {
            // Repaint the bar as the bytes come in, until the download ends.
            let ticker = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(250)).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                }
            });
            let result = fetch.await;
            drop(ticker);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(n) => {
                        eprintln!("[ts] downloaded Node {} to {}", n.version, n.bin.display());
                        this.node_prompt = None;
                        for flavor in [Flavor::Ts, Flavor::Angular, Flavor::Html, Flavor::Css] {
                            let waiting: Vec<PathBuf> = this
                                .node_servers(flavor)
                                .values()
                                .filter(|s| matches!(s.stage, TsStage::NeedsNode(_)))
                                .map(|s| s.root.clone())
                                .collect();
                            for root in waiting {
                                this.restart_node(flavor, &root, cx);
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("[ts] Node could not be downloaded: {e:#}");
                        if let Some(p) = this.node_prompt.as_mut() {
                            p.progress = None;
                            p.error = Some(format!("{e:#}"));
                        }
                    }
                }
                cx.emit(HubEvent::Changed);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Not now: hide the Node bar for this session.
    pub fn dismiss_node(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.node_prompt.as_mut()
            && p.progress.is_none()
        {
            p.dismissed = true;
        }
        cx.notify();
    }

    /// The TypeScript server the status bar speaks of: the one of the project `path` lies
    /// in, else the only one.
    pub fn ts_server_for(&self, path: Option<&Path>) -> Option<&TsServer> {
        self.node_server_for(Flavor::Ts, path)
    }

    /// A flavor's server the status bar speaks of: the one of the folder `path` lies in,
    /// else the only one.
    pub fn node_server_for(&self, flavor: Flavor, path: Option<&Path>) -> Option<&TsServer> {
        let servers = self.node_servers(flavor);
        let by_path = path
            .and_then(|p| servers.values().filter(|s| p.starts_with(&s.root)).max_by_key(|s| s.root.as_os_str().len()));
        by_path.or_else(|| if servers.len() == 1 { servers.values().next() } else { None })
    }

    /// Stop the TypeScript server of `root` and forget it.
    pub fn stop_ts_server(&mut self, root: &Path) {
        self.stop_node_server(Flavor::Ts, root);
    }

    /// Stop a flavor's server of `root` and forget it.
    pub fn stop_node_server(&mut self, flavor: Flavor, root: &Path) {
        let Some(mut server) = self.node_servers_mut(flavor).remove(root) else { return };
        server.stopped = true;
        for task in server._tasks.drain(..) {
            task.detach();
        }
        let Some(client) = server.client.take() else { return };
        eprintln!(
            "[{}] stopping the {} server for {} (pid {})",
            flavor.tag(),
            flavor.name(),
            root.display(),
            client.pid()
        );
        std::thread::spawn(move || client.shutdown_blocking(Duration::from_secs(3)));
    }

    /// Stop the TypeScript server of `root` and start it again (Restart in the status bar).
    pub fn restart_ts(&mut self, root: &Path, cx: &mut Context<Self>) {
        self.restart_node(Flavor::Ts, root, cx);
    }

    /// Stop a flavor's server of `root` and start it again.
    pub fn restart_node(&mut self, flavor: Flavor, root: &Path, cx: &mut Context<Self>) {
        self.stop_node_server(flavor, root);
        self.ensure_node_server(flavor, root, cx);
    }
}

/// What `wanted` asks for, as the Node bar says it (`22`, `20 or newer`), empty for any.
fn wanted_label(wanted: &node::Wanted) -> String {
    wanted
        .exact
        .clone()
        .or(wanted.major.map(|m| m.to_string()))
        .or(wanted.min_major.map(|m| t!("editor-or-newer", m = m.to_string())))
        .unwrap_or_default()
}
