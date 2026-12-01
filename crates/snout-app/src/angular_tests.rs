//! Angular, HTML and CSS: which server a template, a page or a style sheet goes to, and,
//! with Node, a template that reaches its component and a component that reaches its
//! template; and reformatting with the project's Prettier.

use std::path::Path;
use std::time::Instant;

use serde_json::{Value, json};

use crate::lang::node;
use crate::lang::typescript::{self, Flavor};

fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn an_angular_workspace_is_found_with_its_major() {
    let host = snout_host::local();
    let dir = crate::tests::scratch_dir("ng-detect");
    write(&dir, "shop/angular.json", "{}");
    write(&dir, "shop/package.json", r#"{ "dependencies": { "@angular/core": "^18.0.1" } }"#);
    write(&dir, "shop/src/app/cart.component.html", "<p></p>");
    write(&dir, "nx/package.json", r#"{ "devDependencies": { "@angular/core": "~17.3.0" } }"#);
    write(&dir, "nx/apps/web/src/main.ts", "");
    write(&dir, "plain/package.json", r#"{ "dependencies": { "react": "18" } }"#);
    write(&dir, "plain/index.html", "<p></p>");
    let shop = dir.join("shop");
    let template = shop.join("src/app/cart.component.html");
    assert_eq!(typescript::angular_root(&*host, &template, Some(&dir)).as_deref(), Some(shop.as_path()));
    assert_eq!(typescript::angular_major(&*host, &shop), Some(18), "from package.json");
    write(&dir, "shop/node_modules/@angular/core/package.json", r#"{ "version": "18.2.13" }"#);
    assert_eq!(typescript::angular_major(&*host, &shop), Some(18), "from the installed package");
    let nx = dir.join("nx");
    assert_eq!(
        typescript::angular_root(&*host, &nx.join("apps/web/src/main.ts"), Some(&dir)).as_deref(),
        Some(nx.as_path())
    );
    assert_eq!(typescript::angular_major(&*host, &nx), Some(17));
    assert_eq!(typescript::angular_root(&*host, &dir.join("plain/index.html"), Some(&dir)), None, "not Angular");
    let inside = shop.join("node_modules/@angular/core/index.html");
    assert_eq!(typescript::angular_root(&*host, &inside, Some(&dir)), None, "never inside node_modules");
    assert!(typescript::is_html(&template) && typescript::is_html(Path::new("a/B.HTM")));
    assert!(!typescript::is_html(Path::new("a/b.xhtml")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn each_server_serves_its_own_documents() {
    use crate::lang::hub::DocKind;
    assert_eq!(Flavor::Ts.doc_kind(), DocKind::Ts);
    assert_eq!(Flavor::Angular.doc_kind(), DocKind::Ng);
    assert_eq!(Flavor::Html.doc_kind(), DocKind::Html);
    // A component's TypeScript server has no answer: its Angular server is asked.
    assert!(typescript::angular_fallback("textDocument/definition"));
    assert!(!typescript::angular_fallback("textDocument/formatting"));
    assert!(typescript::empty_answer(&Value::Null));
    assert!(typescript::empty_answer(&json!([])));
    assert!(typescript::empty_answer(&json!({ "isIncomplete": false, "items": [] })));
    assert!(!typescript::empty_answer(&json!([{ "uri": "file:///a.ts" }])));
}

/// The fixture's Angular 18, installed once into a folder runs share.
fn angular_modules(node: &node::Node) -> Option<std::path::PathBuf> {
    let host = snout_host::local();
    let dir = std::env::temp_dir().join("snout-test-angular-18");
    if dir.join("node_modules/@angular/core/package.json").is_file() && dir.join("node_modules/typescript").is_dir() {
        return Some(dir);
    }
    let npm = typescript::npm_cli(&*host, node)?;
    std::fs::create_dir_all(&dir).ok()?;
    let out = std::process::Command::new(&node.bin)
        .arg(npm)
        .args(["install", "--prefix"])
        .arg(&dir)
        .args(["--no-audit", "--no-fund", "--no-save", "--loglevel=error"])
        .args(["@angular/core@18", "@angular/common@18", "rxjs@7", "tslib@2", "typescript@5.4", "zone.js@0.14"])
        .env("PATH", typescript::path_with(&*host, node))
        .output()
        .ok()?;
    if !out.status.success() {
        println!("angular: npm install failed: {}", String::from_utf8_lossy(&out.stderr));
        return None;
    }
    Some(dir)
}

#[gpui::test]
fn a_template_reaches_its_component_and_back(cx: &mut gpui::TestAppContext) {
    use crate::lang_tests::{TestWorkspace, editor_of, pump_until};
    use crate::model::Action;
    use crate::tests::{act, open, with_repo};
    let host = snout_host::local();
    let Some(node) = node::discover(&*host).into_iter().next() else {
        println!("angular: skipped; needs Node");
        return;
    };
    let Some(modules) = angular_modules(&node) else {
        println!("angular: skipped; Angular could not be installed");
        return;
    };
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("ng-app");
    write(&repo, "angular.json", r#"{ "version": 1, "projects": {} }"#);
    write(&repo, "package.json", r#"{ "name": "ng-app", "dependencies": { "@angular/core": "^18.0.0" } }"#);
    write(
        &repo,
        "tsconfig.json",
        r#"{ "compilerOptions": { "target": "ES2022", "module": "ES2022", "moduleResolution": "bundler",
             "experimentalDecorators": true, "strict": true, "skipLibCheck": true } }"#,
    );
    write(
        &repo,
        "src/app/hello.component.ts",
        "import { Component } from '@angular/core';\n\n@Component({\n  selector: 'app-hello',\n  standalone: true,\n  templateUrl: './hello.component.html',\n})\nexport class HelloComponent {\n  greeting = 'hi';\n}\n",
    );
    write(&repo, "src/app/hello.component.html", "<p>{{ greeting }}</p>\n<p>{{ missing }}</p>\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(modules.join("node_modules"), repo.join("node_modules")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(modules.join("node_modules"), repo.join("node_modules")).unwrap();

    cx.update(|cx| cx.set_global(crate::lang::hub::LangEnabled(true)));
    let (model, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|_, cx| cx.set_global(TestWorkspace(ws.clone())));
    let hub = cx.update(|_, cx| ws.read(cx).hub.clone());
    let temp = std::env::temp_dir();
    cx.update(|_, cx| {
        hub.update(cx, |h, _| {
            h.ts_install_dir = Some(temp.join("snout-test-vtsls").join(typescript::VTSLS_VERSION));
            h.ng_install_dir = Some(temp.join("snout-test-angular-ls"));
        })
    });
    let template = repo.join("src/app/hello.component.html");
    let component = repo.join("src/app/hello.component.ts");
    act(&model, cx, Action::OpenFile(template.clone(), None));
    let editor = editor_of(&ws, &template, cx).expect("the template opens");
    let started = Instant::now();
    let ready = pump_until(cx, 300, |cx| cx.update(|_, cx| hub.read(cx).ng.get(&repo).is_some_and(|s| s.ready())));
    let stage = cx.update(|_, cx| hub.read(cx).ng.get(&repo).map(|s| s.status()));
    assert!(ready, "the Angular server starts within five minutes ({stage:?})");
    assert!(cx.update(|_, cx| hub.read(cx).html.is_empty()), "a template never goes to the HTML server");
    assert!(cx.update(|_, cx| hub.read(cx).servers.is_empty()), "no Java engine started");
    let status = cx.update(|_, cx| ws.read(cx).status.read(cx).java_status(cx)).expect("a status");
    assert!(status.0.starts_with("Angular: "), "{status:?}");

    // Asked again until the server has read the project.
    let ask = |cx: &mut gpui::VisualTestContext, path: &Path, root: &Path, method: &str, line: u32, character: u32| {
        let uri = snout_lang::uri::from_path(path);
        let params = json!({
            "textDocument": { "uri": uri.as_str() }, "position": { "line": line, "character": character },
            "context": { "includeDeclaration": false }
        });
        let call = cx.update(|_, cx| hub.read(cx).request_doc(&uri, root, method, params));
        futures::executor::block_on(call).unwrap_or(Value::Null)
    };
    let mut found = Value::Null;
    let reached = pump_until(cx, 180, |cx| {
        found = ask(cx, &template, &repo, "textDocument/definition", 0, 8);
        found.to_string().contains("hello.component.ts")
    });
    assert!(reached, "{{{{ greeting }}}} goes to the component: {found}");
    println!("angular: template to component after {:.1} s", started.elapsed().as_secs_f32());
    assert!(found.to_string().contains("\"line\":8"), "to the field: {found}");
    let flagged = pump_until(cx, 60, |cx| {
        cx.update(|_, cx| editor.read(cx).problems.iter().any(|d| d.message.contains("missing")))
    });
    assert!(flagged, "a name the component lacks is a problem");

    // The component's templateUrl goes to the template, through the Angular server.
    act(&model, cx, Action::OpenFile(component.clone(), None));
    let mut back = Value::Null;
    let returned = pump_until(cx, 180, |cx| {
        back = ask(cx, &component, &repo, "textDocument/definition", 5, 20);
        back.to_string().contains("hello.component.html")
    });
    assert!(returned, "templateUrl goes to the template: {back}");

    // With Angular's plugin, the field's references from the component reach the template.
    let plugged = pump_until(cx, 120, |cx| {
        cx.update(|_, cx| hub.read(cx).ts.get(&repo).is_some_and(|s| s.ready() && s.plugin.is_some()))
    });
    assert!(plugged, "vtsls runs with Angular's plugin");
    let mut refs = Value::Null;
    let referenced = pump_until(cx, 120, |cx| {
        refs = ask(cx, &component, &repo, "textDocument/references", 8, 3);
        refs.to_string().contains("hello.component.html")
    });
    assert!(referenced, "the template uses the field: {refs}");

    // Go to Class and Go to Symbol find the project's TypeScript.
    let mut classes = Value::Null;
    let listed = pump_until(cx, 60, |cx| {
        let calls = cx
            .update(|_, cx| hub.read(cx).project_requests(&repo, "workspace/symbol", &json!({ "query": "HelloComp" })));
        classes = Value::Array(
            calls
                .into_iter()
                .filter_map(|c| futures::executor::block_on(c).ok())
                .flat_map(|v| v.as_array().cloned().unwrap_or_default())
                .collect(),
        );
        classes.to_string().contains("\"name\":\"HelloComponent\"")
    });
    assert!(listed, "Go to Class finds the component: {classes}");
    assert!(cx.update(|_, cx| ws.read(cx).workspace_symbols(cx).is_some()), "Search Everywhere has symbols");
    cx.update(|_, cx| hub.update(cx, |h, _| h.shutdown_all()));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_page_outside_angular_gets_the_html_server(cx: &mut gpui::TestAppContext) {
    use crate::lang_tests::{TestWorkspace, editor_of, pump_until};
    use crate::model::Action;
    use crate::tests::{act, open, with_repo};
    if node::discover(&*snout_host::local()).is_empty() {
        println!("html: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("html-site");
    write(&repo, "package.json", r#"{ "name": "site" }"#);
    write(&repo, "index.html", "<!doctype html>\n<html>\n<body>\n<di\n</body>\n</html>\n");
    cx.update(|cx| cx.set_global(crate::lang::hub::LangEnabled(true)));
    let (model, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|_, cx| cx.set_global(TestWorkspace(ws.clone())));
    let hub = cx.update(|_, cx| ws.read(cx).hub.clone());
    let install = std::env::temp_dir().join("snout-test-html-ls");
    cx.update(|_, cx| hub.update(cx, |h, _| h.html_install_dir = Some(install)));
    let page = repo.join("index.html");
    act(&model, cx, Action::OpenFile(page.clone(), None));
    assert!(editor_of(&ws, &page, cx).is_some(), "the page opens");
    let ready = pump_until(cx, 300, |cx| cx.update(|_, cx| hub.read(cx).html.get(&repo).is_some_and(|s| s.ready())));
    let stage = cx.update(|_, cx| hub.read(cx).html.get(&repo).map(|s| s.status()));
    assert!(ready, "the HTML server starts within five minutes ({stage:?})");
    assert!(cx.update(|_, cx| hub.read(cx).ng.is_empty() && hub.read(cx).ts.is_empty()), "nothing else starts");
    let uri = snout_lang::uri::from_path(&page);
    let mut items = Value::Null;
    let offered = pump_until(cx, 60, |cx| {
        let params = json!({ "textDocument": { "uri": uri.as_str() }, "position": { "line": 3, "character": 3 } });
        let call = cx.update(|_, cx| hub.read(cx).request_doc(&uri, &repo, "textDocument/completion", params));
        items = futures::executor::block_on(call).unwrap_or(Value::Null);
        items.to_string().contains("\"label\":\"div\"")
    });
    assert!(offered, "completion offers <div>: {}", items.to_string().chars().take(300).collect::<String>());
    cx.update(|_, cx| hub.update(cx, |h, _| h.shutdown_all()));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_style_sheet_gets_the_css_server(cx: &mut gpui::TestAppContext) {
    use crate::lang_tests::{TestWorkspace, editor_of, pump_until};
    use crate::model::Action;
    use crate::tests::{act, open, with_repo};
    if node::discover(&*snout_host::local()).is_empty() {
        println!("css: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("css-site");
    write(&repo, "package.json", r#"{ "name": "site" }"#);
    // Tailwind's at rules are no problem; a property CSS lacks is.
    write(&repo, "src/app.scss", "$gap: 4px;\n.card {\n  @apply flex;\n  margin: $gap;\n  colr: red;\n  col\n}\n");
    cx.update(|cx| cx.set_global(crate::lang::hub::LangEnabled(true)));
    let (model, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|_, cx| cx.set_global(TestWorkspace(ws.clone())));
    let hub = cx.update(|_, cx| ws.read(cx).hub.clone());
    let install = std::env::temp_dir().join("snout-test-html-ls");
    cx.update(|_, cx| hub.update(cx, |h, _| h.html_install_dir = Some(install)));
    let sheet = repo.join("src/app.scss");
    act(&model, cx, Action::OpenFile(sheet.clone(), None));
    let editor = editor_of(&ws, &sheet, cx).expect("the style sheet opens");
    let ready = pump_until(cx, 300, |cx| cx.update(|_, cx| hub.read(cx).css.get(&repo).is_some_and(|s| s.ready())));
    let stage = cx.update(|_, cx| hub.read(cx).css.get(&repo).map(|s| s.status()));
    assert!(ready, "the CSS server starts within five minutes ({stage:?})");
    assert!(cx.update(|_, cx| hub.read(cx).ts.is_empty() && hub.read(cx).html.is_empty()), "nothing else starts");
    let status = cx.update(|_, cx| ws.read(cx).status.read(cx).java_status(cx)).expect("a status");
    assert!(status.0.starts_with("CSS: "), "{status:?}");
    let uri = snout_lang::uri::from_path(&sheet);
    let mut items = Value::Null;
    let offered = pump_until(cx, 60, |cx| {
        let params = json!({ "textDocument": { "uri": uri.as_str() }, "position": { "line": 5, "character": 5 } });
        let call = cx.update(|_, cx| hub.read(cx).request_doc(&uri, &repo, "textDocument/completion", params));
        items = futures::executor::block_on(call).unwrap_or(Value::Null);
        items.to_string().contains("\"label\":\"color\"")
    });
    assert!(offered, "completion offers color: {}", items.to_string().chars().take(300).collect::<String>());
    let flagged =
        pump_until(cx, 60, |cx| cx.update(|_, cx| editor.read(cx).problems.iter().any(|d| d.message.contains("colr"))));
    let problems: Vec<String> = cx.update(|_, cx| editor.read(cx).problems.iter().map(|d| d.message.clone()).collect());
    assert!(flagged, "an unknown property is a problem: {problems:?}");
    assert!(!problems.iter().any(|m| m.contains("apply")), "Tailwind's @apply is not: {problems:?}");
    cx.update(|_, cx| hub.update(cx, |h, _| h.shutdown_all()));
    let _ = std::fs::remove_dir_all(repo);
}

/// The fixture's Prettier with the organize imports plugin, installed once into a folder
/// runs share.
fn prettier_modules(node: &node::Node) -> Option<std::path::PathBuf> {
    let host = snout_host::local();
    let dir = std::env::temp_dir().join("snout-test-prettier-3");
    if dir.join("node_modules/prettier-plugin-organize-imports/package.json").is_file() {
        return Some(dir);
    }
    let npm = typescript::npm_cli(&*host, node)?;
    std::fs::create_dir_all(&dir).ok()?;
    let out = std::process::Command::new(&node.bin)
        .arg(npm)
        .args(["install", "--prefix"])
        .arg(&dir)
        .args(["--no-audit", "--no-fund", "--no-save", "--loglevel=error"])
        .args(["prettier@3.3.0", "prettier-plugin-organize-imports@3.2.4", "typescript@5.4"])
        .env("PATH", typescript::path_with(&*host, node))
        .output()
        .ok()?;
    if !out.status.success() {
        println!("prettier: npm install failed: {}", String::from_utf8_lossy(&out.stderr));
        return None;
    }
    Some(dir)
}

#[gpui::test]
fn reformat_uses_the_projects_prettier_with_its_plugins(cx: &mut gpui::TestAppContext) {
    use crate::lang::prettier::{self, Formatted};
    use crate::lang_tests::{editor_of, pump_until};
    use crate::model::Action;
    use crate::tests::{act, open, with_repo};
    let host = snout_host::local();
    let Some(node) = node::discover(&*host).into_iter().next() else {
        println!("prettier: skipped; needs Node");
        return;
    };
    let Some(modules) = prettier_modules(&node) else {
        println!("prettier: skipped; Prettier could not be installed");
        return;
    };
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("prettier-app");
    write(&repo, "package.json", r#"{ "name": "app", "devDependencies": { "prettier": "3.3.0" } }"#);
    // As bamboo-ui has it: tabs, single quotes, wide lines, imports organized.
    write(
        &repo,
        ".prettierrc",
        r#"{ "printWidth": 200, "useTabs": true, "tabWidth": 4, "singleQuote": true, "plugins": ["prettier-plugin-organize-imports"] }"#,
    );
    write(&repo, ".editorconfig", "root = true\n[*]\nindent_style = space\n");
    write(&repo, ".prettierignore", "src/generated\n");
    write(&repo, "tsconfig.json", r#"{ "compilerOptions": { "strict": true } }"#);
    write(&repo, "src/app/b.ts", "export const b = 1;\nexport const unused = 2;\n");
    let source = "import { unused, b } from \"./b\";\nexport function f() {\n  return b+1\n}\n";
    write(&repo, "src/app/a.ts", source);
    write(&repo, "src/app/a.component.html", "<div><span *ngIf=\"x\">{{x|json}}</span></div>\n");
    write(&repo, "src/generated/g.ts", "export const g=1\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(modules.join("node_modules"), repo.join("node_modules")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(modules.join("node_modules"), repo.join("node_modules")).unwrap();

    let file = repo.join("src/app/a.ts");
    let found = prettier::find(&*host, &file, Some(&repo)).expect("the project uses Prettier");
    let run =
        |name: &str, text: &str, range| prettier::format(&*host, &node.bin, &found, &repo.join(name), text, range);
    assert_eq!(
        run("src/app/a.ts", source, None),
        Ok(Formatted::Text("import { b } from './b';\nexport function f() {\n\treturn b + 1;\n}\n".into())),
        "its options and its plugin, over .editorconfig"
    );
    let Ok(Formatted::Text(template)) =
        run("src/app/a.component.html", "<div><span *ngIf=\"x\">{{x|json}}</span></div>\n", None)
    else {
        panic!("a template formats");
    };
    assert!(template.contains("{{ x | json }}"), "as Angular reads it: {template}");
    assert_eq!(run("src/generated/g.ts", "export const g=1\n", None), Ok(Formatted::Skipped), ".prettierignore");
    let broken = run("src/app/a.ts", "export function (\n", None).expect_err("a syntax error");
    assert!(broken.contains("(1:"), "says where: {broken}");
    let two = "const a=1\nconst b=2\n";
    let Ok(Formatted::Text(ranged)) = run("src/app/a.ts", two, Some(10..19)) else { panic!("a range formats") };
    assert_eq!(ranged, "const a=1\nconst b = 2;\n", "only the selected statement");

    // ⇧⌥F in the editor: the change is one edit, the caret kept.
    let (model, ws, cx) = open(cx, with_repo(&repo));
    act(&model, cx, Action::OpenFile(file.clone(), None));
    let editor = editor_of(&ws, &file, cx).expect("the file opens");
    pump_until(cx, 30, |cx| cx.update(|_, cx| !editor.read(cx).loading));
    editor.update_in(cx, |e, window, cx| e.format_document(window, cx));
    let text = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| editor.read(cx).state.read(cx).text().to_string());
    let formatted = pump_until(cx, 60, |cx| text(cx).contains("\treturn b + 1;"));
    assert!(formatted, "Prettier reformatted the file: {}", text(cx));
    assert!(!text(cx).contains("unused"), "and organized its imports");
    let _ = std::fs::remove_dir_all(repo);
}
