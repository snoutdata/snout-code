//! Vitest, Jest and Cypress: packages found as suites, run icons in their test files, and
//! runs into the Tests window through our reporters (here driven by stand-ins for the
//! runners, which call the reporters as Vitest 3, Jest 29 and Cypress 13 do).

use std::path::{Path, PathBuf};

use crate::jstest::{Runner, Scope, Suite};
use crate::lang::node;
use crate::lang_tests::{editor_of, pump_until};
use crate::model::Action;
use crate::playwright::report::State;
use crate::run::Target;
use crate::tests::{act, open, scratch_dir, with_repo};

fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn fixtures() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/jstest")).to_owned()
}

/// A package at `dir` that tests with `runner`, the stand-in installed as its program.
pub(crate) fn suite_package(dir: &Path, runner: Runner) {
    match runner {
        Runner::Vitest => {
            write(dir, "package.json", r#"{ "name": "cart", "devDependencies": { "vitest": "^3.2.0" } }"#);
            write(
                dir,
                "node_modules/vitest/package.json",
                r#"{ "version": "3.2.7", "bin": { "vitest": "./vitest.mjs" } }"#,
            );
            std::fs::copy(fixtures().join("fake-vitest.mjs"), dir.join("node_modules/vitest/vitest.mjs")).unwrap();
            write(
                dir,
                "src/cart.test.ts",
                "import { describe, it, expect } from 'vitest';\n\ndescribe('cart', () => {\n  it('adds items', () => {\n    expect(1).toBe(1);\n  });\n\n  it('totals', () => {\n    expect(40).toBe(42);\n  });\n});\n",
            );
        }
        Runner::Jest => {
            write(dir, "package.json", r#"{ "name": "math", "devDependencies": { "jest": "^29.7.0" } }"#);
            write(dir, "node_modules/jest/package.json", r#"{ "version": "29.7.0", "bin": "./bin/jest.js" }"#);
            std::fs::create_dir_all(dir.join("node_modules/jest/bin")).unwrap();
            std::fs::copy(fixtures().join("fake-jest.js"), dir.join("node_modules/jest/bin/jest.js")).unwrap();
            write(
                dir,
                "math.test.js",
                "describe('math', () => {\n  test('adds', () => {});\n\n  test('divides', () => {});\n});\n",
            );
        }
        Runner::Cypress => {
            let json = r#"{ "name": "shop", "devDependencies": { "cypress": "^13.6.4" }, "scripts": { "test": "cypress run", "both": "cypress run && echo done" } }"#;
            write(dir, "package.json", json);
            write(dir, "cypress.config.js", "module.exports = { e2e: {} };\n");
            write(
                dir,
                "node_modules/cypress/package.json",
                r#"{ "version": "13.6.4", "bin": { "cypress": "bin/cypress" } }"#,
            );
            std::fs::create_dir_all(dir.join("node_modules/cypress/bin")).unwrap();
            std::fs::copy(fixtures().join("fake-cypress.js"), dir.join("node_modules/cypress/bin/cypress")).unwrap();
            write(
                dir,
                "cypress/e2e/cart.cy.js",
                "describe('cart', () => {\n  it('adds items', () => {\n    cy.wrap(1).should('eq', 1);\n  });\n\n  it('fails to total', () => {\n    expect(2 * 2).to.eq(5);\n  });\n});\n",
            );
            write(dir, "cypress/e2e/login.cy.js", "it('signs in', () => {});\n");
            write(dir, "cypress/support/e2e.js", "// not a spec\n");
        }
    }
}

fn args_of(dir: &Path, runner: Runner) -> Vec<String> {
    let name = match runner {
        Runner::Vitest => "vitest-args.json",
        Runner::Jest => "jest-args.json",
        Runner::Cypress => "cypress-args.json",
    };
    serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
}

#[test]
fn packages_test_with_the_runner_they_depend_on_or_configure() {
    let host = snout_host::local();
    let repo = scratch_dir("jstest-suites");
    write(&repo, "package.json", r#"{ "name": "shop", "workspaces": ["apps/*"] }"#);
    suite_package(&repo.join("apps/web"), Runner::Vitest);
    suite_package(&repo.join("apps/api"), Runner::Jest);
    write(&repo, "tools/package.json", r#"{ "name": "tools" }"#);
    write(&repo, "tools/vitest.config.ts", "export default {};\n");
    let found = crate::jstest::suites(&*host, &repo);
    let labels: Vec<String> = found.iter().map(|s| s.label(&repo)).collect();
    assert_eq!(labels, ["Jest in apps/api", "Vitest in apps/web", "Vitest in tools"]);
    let file = repo.join("apps/web/src/cart.test.ts");
    assert_eq!(
        crate::jstest::suite_of(&*host, &file, &repo),
        Some(Suite { dir: repo.join("apps/web"), runner: Runner::Vitest })
    );
    assert_eq!(
        crate::jstest::cli(&*host, &repo.join("apps/api"), Runner::Jest),
        Some(repo.join("apps/api/node_modules/jest/bin/jest.js"))
    );
    assert_eq!(crate::jstest::cli(&*host, &repo.join("tools"), Runner::Vitest), None, "not installed");
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn a_test_runs_by_its_file_and_full_name_and_debugs_in_one_process() {
    let host = snout_host::local();
    let dir = scratch_dir("jstest-launch");
    suite_package(&dir, Runner::Jest);
    let n = node::Node { bin: "/n/bin/node".into(), version: "22.12.0".into(), major: 22 };
    let scope = Scope::At { file: dir.join("math.test.js"), path: vec!["math".into(), "adds".into()], group: false };
    let l = crate::jstest::test_launch(&*host, &dir, &dir, &n, Runner::Jest, &scope, true).unwrap();
    assert!(l.report && l.debug_node.is_some());
    let has = |a: &str| l.args.iter().any(|x| x == a);
    assert!(has("--runInBand") && has("--testLocationInResults") && has(r"math\.test\.js"), "{:?}", l.args);
    assert_eq!(&l.args[l.args.len() - 2..], ["-t", "math adds$"]);
    assert_eq!(l.title, "adds");
    suite_package(&dir, Runner::Vitest);
    let all = crate::jstest::test_launch(&*host, &dir, &dir, &n, Runner::Vitest, &Scope::All, false).unwrap();
    assert_eq!(all.args[1..3], ["run".to_owned(), "--reporter=default".to_owned()]);
    assert!(!all.args.iter().any(|a| a == "-t" || a == "--pool=forks"));
    assert_eq!(all.title, "Vitest");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_vitest_file_gets_icons_and_its_test_runs_into_the_tests_window(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("vitest runs: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-vitest");
    suite_package(&repo, Runner::Vitest);
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).root.is_some()));
    assert!(found, "the Tests window has the package's tests");
    let file = repo.join("src/cart.test.ts");
    act(&model, cx, Action::OpenFile(file.clone(), None));
    let editor = editor_of(&ws, &file, cx).expect("the test file opens");
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| editor.read(cx).runnables.is_some()));
    assert!(found);
    let r = cx.update(|_, cx| editor.read(cx).runnables.clone()).unwrap();
    let lines: Vec<(u32, Vec<String>)> = r
        .items
        .iter()
        .map(|i| match &i.target {
            Target::JsTest { path, runner: Runner::Vitest, .. } => (i.line, path.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    let p = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(lines, [(2, p(&["cart"])), (3, p(&["cart", "adds items"])), (7, p(&["cart", "totals"]))]);
    let target = r.at_line(8).unwrap().clone();
    cx.update(|_, cx| runs.update(cx, |r, cx| r.run_target(&target, None, false, cx)));
    let done =
        pump_until(cx, 30, |cx| cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.ended.is_some())));
    assert!(done, "the run ends");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        let run = s.playwright.as_ref().expect("the Tests window follows it");
        assert_eq!(run.runner, Some(Runner::Vitest));
        let c = run.counts();
        assert_eq!((c.total, c.passed, c.failed), (2, 1, 1), "{}", s.console_text());
        let failed = run.failures()[0];
        assert_eq!((failed.path.clone(), failed.line), (p(&["cart", "totals"]), 8));
        assert_eq!(failed.last_try().unwrap().errors[0].headline(), "expected 40 to be 42");
        assert_eq!(run.location(&failed.id), Some((file.clone(), 8)));
        assert!(s.console_text().contains("RUN  v3.2.7"), "Vitest's own output shows: {}", s.console_text());
        let t = tests.read(cx);
        assert_eq!(t.unit(cx), Some(Suite { dir: repo.clone(), runner: Runner::Vitest }));
        assert!(t.unit_run(cx));
    });
    let args = args_of(&repo, Runner::Vitest);
    assert!(args.iter().any(|a| a == "src/cart.test.ts"), "{args:?}");
    assert_eq!(&args[args.len() - 2..], ["-t", "cart totals$"]);
    // Rerun failed: the failed one, by its name.
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::LastFailed, cx)));
    let again = pump_until(cx, 30, |cx| {
        cx.update(|_, cx| {
            let r = runs.read(cx);
            r.sessions.len() >= 2 && r.sessions.last().is_some_and(|s| s.ended.is_some())
        })
    });
    assert!(again);
    let args = args_of(&repo, Runner::Vitest);
    assert_eq!(&args[args.len() - 2..], ["-t", "cart totals$"]);
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_jest_run_shows_every_test_skipped_ones_too(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("jest runs: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-jest");
    suite_package(&repo, Runner::Jest);
    let (_, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).root.is_some()));
    assert!(found);
    // Run all, from the Tests window.
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::All, cx)));
    let done =
        pump_until(cx, 30, |cx| cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.ended.is_some())));
    assert!(done);
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        assert_eq!(s.title, "Jest");
        let run = s.playwright.as_ref().unwrap();
        let states: Vec<(String, State)> =
            run.order.iter().map(|id| (run.tests[id].path.join(" "), run.state_of(id))).collect();
        assert_eq!(
            states,
            [
                ("math adds".to_owned(), State::Passed),
                ("math divides".to_owned(), State::Failed),
                ("later".to_owned(), State::Skipped)
            ]
        );
        let failed = run.failures()[0];
        let e = &failed.last_try().unwrap().errors[0];
        assert_eq!(e.headline(), "Error: expect(received).toBe(expected)");
        assert_eq!(e.location.line, Some(6), "where the failure points");
    });
    let args = args_of(&repo, Runner::Jest);
    assert!(!args.iter().any(|a| a == "-t"), "every test: {args:?}");
    let _ = std::fs::remove_dir_all(repo);
}

/// Real runs of installed packages, under the real js-debug (downloaded as the app does):
/// `SNOUT_VITEST_DIR` and `SNOUT_JEST_DIR` name packages with the runner installed and a
/// `describe('math')` whose `adds` test sits on line 3 and computes `1 + 2` on line 4 (from
/// 1). Each runs, then debugs that test, stopping on line 4. Run by hand with `--ignored`.
#[gpui::test]
#[ignore]
fn real_vitest_and_jest_tests_run_and_stop_at_breakpoints(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let dirs: Vec<(PathBuf, Runner, &str)> =
        [("SNOUT_VITEST_DIR", Runner::Vitest, "src/math.test.ts"), ("SNOUT_JEST_DIR", Runner::Jest, "math.test.js")]
            .into_iter()
            .filter_map(|(var, r, f)| std::env::var(var).ok().map(|d| (PathBuf::from(d), r, f)))
            .collect();
    assert!(!dirs.is_empty(), "set SNOUT_VITEST_DIR or SNOUT_JEST_DIR");
    let (_, ws, cx) = open(cx, with_repo(&dirs[0].0));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    for (dir, runner, file) in dirs {
        let file = dir.join(file);
        let path = vec!["math".to_owned(), "adds".to_owned()];
        let scope = Scope::At { file: file.clone(), path: path.clone(), group: false };
        cx.update(|_, cx| runs.update(cx, |r, cx| r.start_js_tests(dir.clone(), runner, scope.clone(), false, cx)));
        let done = pump_until(cx, 60, |cx| {
            cx.update(|_, cx| {
                runs.read(cx).sessions.last().is_some_and(|s| s.ended.is_some() && s.playwright.is_some())
            })
        });
        assert!(done);
        cx.update(|_, cx| {
            let s = runs.read(cx).sessions.last().unwrap();
            let run = s.playwright.as_ref().unwrap();
            let adds = run.tests.values().find(|t| t.path == path).unwrap_or_else(|| panic!("{}", s.console_text()));
            assert_eq!(run.state_of(&adds.id), State::Passed, "{}", s.console_text());
            assert_eq!(adds.line, 3);
            println!("{}: ran, {} tests", runner.name(), run.tests.len());
        });
        let started = std::time::Instant::now();
        cx.update(|_, cx| {
            runs.update(cx, |r, cx| {
                r.toggle_breakpoint(&file, 3, cx);
                r.start_js_tests(dir.clone(), runner, scope.clone(), true, cx);
            })
        });
        let paused = pump_until(cx, 120, |cx| {
            cx.update(|_, cx| {
                let r = runs.read(cx);
                r.paused_debug().is_some_and(|id| !r.session(id).unwrap().debug.as_ref().unwrap().locals().is_empty())
            })
        });
        let console = cx.update(|_, cx| runs.read(cx).sessions.last().map(|s| s.console_text()).unwrap_or_default());
        assert!(paused, "{} stops: {console}", runner.name());
        let id = cx.update(|_, cx| runs.read(cx).paused_debug().unwrap());
        cx.update(|_, cx| {
            let d = runs.read(cx).session(id).unwrap().debug.as_ref().unwrap().snapshot();
            assert_eq!(d.exec_point(), Some((file.clone(), 3)));
            println!("{}: stopped after {:?}, {} connections", runner.name(), started.elapsed(), d.targets.len());
        });
        cx.update(|_, cx| runs.update(cx, |r, cx| r.step(id, "continue", cx)));
        let done =
            pump_until(cx, 60, |cx| cx.update(|_, cx| runs.read(cx).session(id).is_some_and(|s| s.ended.is_some())));
        assert!(done, "{} goes on to the end", runner.name());
        cx.update(|_, cx| runs.update(cx, |r, cx| r.toggle_breakpoint(&file, 3, cx)));
    }
}

#[test]
fn a_package_with_cypress_is_a_suite_of_its_own_beside_its_unit_tests() {
    let host = snout_host::local();
    let repo = scratch_dir("cypress-suites");
    suite_package(&repo, Runner::Cypress);
    write(
        &repo,
        "package.json",
        r#"{ "name": "shop", "devDependencies": { "cypress": "^13.6.4", "jest": "^29.7.0" } }"#,
    );
    write(&repo, "src/cart.test.js", "test('x', () => {});\n");
    let found = crate::jstest::suites(&*host, &repo);
    let labels: Vec<String> = found.iter().map(|s| s.label(&repo)).collect();
    assert_eq!(labels, ["Jest", "Cypress"]);
    let suite = |f: &str| crate::jstest::suite_of(&*host, &repo.join(f), &repo).map(|s| s.runner);
    assert_eq!(suite("cypress/e2e/cart.cy.js"), Some(Runner::Cypress));
    assert_eq!(suite("src/cart.test.js"), Some(Runner::Jest));
    let specs = crate::cypress::specs(&*host, &repo);
    assert_eq!(specs, [repo.join("cypress/e2e/cart.cy.js"), repo.join("cypress/e2e/login.cy.js")]);
    assert_eq!(crate::cypress::version(&*host, &repo).as_deref(), Some("13.6.4"));
    // A pattern of its own.
    write(&repo, "cypress.config.js", "module.exports = { e2e: { specPattern: 'cypress/e2e/shop*.cy.js' } };\n");
    write(&repo, "cypress/e2e/shop-home.cy.js", "it('opens', () => {});\n");
    assert_eq!(crate::cypress::specs(&*host, &repo), [repo.join("cypress/e2e/shop-home.cy.js")]);
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn a_cypress_run_names_its_specs_browser_and_environment() {
    let host = snout_host::local();
    let dir = scratch_dir("cypress-launch");
    suite_package(&dir, Runner::Cypress);
    let n = node::Node { bin: "/n/bin/node".into(), version: "22.12.0".into(), major: 22 };
    let scope = Scope::At { file: dir.join("cypress/e2e/cart.cy.js"), path: vec!["cart".into()], group: true };
    let options = crate::cypress::Options { browser: crate::cypress::Browser::Chrome, headed: true };
    let vars = crate::cypress::environment_vars(&[("BASE_URL".into(), "https://staging.test".into())]);
    let l = crate::cypress::run_launch(&*host, &dir, &dir, &n, &scope, &options, vars).unwrap();
    assert_eq!(l.args[1..3], ["run".to_owned(), "--reporter".to_owned()]);
    let after = |f: &str| l.args.iter().position(|a| a == f).map(|i| l.args[i + 1].clone());
    assert_eq!(after("--spec").as_deref(), Some("cypress/e2e/cart.cy.js"), "a test runs its spec");
    assert_eq!(after("--browser").as_deref(), Some("chrome"));
    assert!(l.args.iter().any(|a| a == "--headed") && l.report);
    assert!(l.env.contains(&("CYPRESS_baseUrl".to_owned(), "https://staging.test".to_owned())));
    assert_eq!(l.title, "cart.cy.js");
    let all = crate::cypress::run_launch(&*host, &dir, &dir, &n, &Scope::All, &Default::default(), Vec::new()).unwrap();
    assert!(!all.args.iter().any(|a| a == "--spec" || a == "--browser" || a == "--headed"), "{:?}", all.args);
    assert_eq!(all.title, "Cypress");
    // The script that is `cypress run` gets the reporter; one that chains another command does not.
    assert_eq!(crate::cypress::script_runs_cypress(&*host, &dir, "test"), Some(crate::cypress::Browser::Electron));
    assert_eq!(crate::cypress::script_runs_cypress(&*host, &dir, "both"), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_cypress_run_fills_the_tests_window_and_says_how_to_fix_a_crash(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress runs: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress");
    suite_package(&repo, Runner::Cypress);
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).cypress_suite(cx).is_some()));
    assert!(found, "the Tests window has the package's specs");
    // The spec's icons: at its top level, each running the spec.
    let file = repo.join("cypress/e2e/cart.cy.js");
    act(&model, cx, Action::OpenFile(file.clone(), None));
    let editor = editor_of(&ws, &file, cx).expect("the spec opens");
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| editor.read(cx).runnables.is_some()));
    assert!(found);
    let r = cx.update(|_, cx| editor.read(cx).runnables.clone()).unwrap();
    let lines: Vec<u32> = r.items.iter().map(|i| i.line).collect();
    assert_eq!(lines, [0], "one icon, at the describe (lines from 0)");
    // A new run ended (the Run window keeps the newest sessions).
    let newest =
        |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| runs.read(cx).sessions.last().map_or(0, |s| s.id));
    let ended_after = |before: u64, cx: &mut gpui::VisualTestContext| {
        pump_until(cx, 30, |cx| {
            cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.id > before && s.ended.is_some()))
        })
    };
    // Run all, from the Tests window.
    let before = newest(cx);
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::All, cx)));
    assert!(ended_after(before, cx), "the run ends");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        let run = s.playwright.as_ref().expect("the Tests window follows it");
        assert_eq!(run.runner, Some(Runner::Cypress));
        let c = run.counts();
        assert_eq!((c.total, c.passed, c.failed), (3, 2, 1), "{}", s.console_text());
        let failed = run.failures()[0];
        assert_eq!(failed.path, ["cart", "fails to total"]);
        let e = &failed.last_try().unwrap().errors[0];
        assert_eq!((e.headline().as_str(), e.location.line), ("expected 4 to equal 5", Some(6)));
        assert_eq!(run.location(&failed.id), Some((file.clone(), 6)));
        assert!(s.console_text().contains("✗ fails to total"), "our reporter prints the tests: {}", s.console_text());
        assert!(run.cypress.problems.is_empty());
    });
    // Rerun failed: the spec that failed.
    let before = newest(cx);
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::LastFailed, cx)));
    assert!(ended_after(before, cx));
    let args = args_of(&repo, Runner::Cypress);
    let spec = args.iter().position(|a| a == "--spec").map(|i| args[i + 1].clone());
    assert_eq!(spec.as_deref(), Some("cypress/e2e/cart.cy.js"), "{args:?}");
    // An environment whose variables make the stand-in crash as it ends: the problem, and its fixes.
    let env = crate::run::config::Environment {
        name: "crashy".into(),
        vars: [("FAKE_CYPRESS_CRASH".to_owned(), "1".to_owned())].into_iter().collect(),
        ..Default::default()
    };
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_environments(vec![env], Some("crashy".into()), cx)));
    let before = newest(cx);
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::All, cx)));
    assert!(ended_after(before, cx), "the crashing run ends");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        let run = s.playwright.as_ref().unwrap();
        assert_eq!(run.cypress.problems, [crate::cypress::Problem::Crashed { signal: "SIGSEGV".into() }]);
        assert_eq!(run.environment.as_deref(), Some("crashy"));
        // The agent hears the crash as the Tests window tells it, with the package's Cypress.
        let host = snout_host::local();
        let answer = crate::claude_ide::capabilities::run::test_run_results(&*host, s, run);
        let detail = answer["problems"][0]["detail"].as_str().unwrap_or_default().to_owned();
        assert!(detail.contains("13.6.4") && !detail.contains("the results stand"), "{answer}");
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    // Run Again, the fix that needs nothing installed: the same run starts again.
    let before = newest(cx);
    cx.update(|_, cx| tests.update(cx, |t, cx| t.fix(crate::cypress::Fix::RunAgain, cx)));
    assert!(ended_after(before, cx), "it runs again");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        assert_eq!(s.playwright.as_ref().unwrap().runner, Some(Runner::Cypress), "the run again is Cypress's too");
    });
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn the_npm_script_that_runs_cypress_reports_to_the_tests_window(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress script: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-script");
    suite_package(&repo, Runner::Cypress);
    // `npm run test` runs `cypress run` from node_modules/.bin, as npm links it.
    std::fs::create_dir_all(repo.join("node_modules/.bin")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../cypress/bin/cypress", repo.join("node_modules/.bin/cypress")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(repo.join("node_modules/cypress/bin/cypress"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    // On Windows npm links it as a .cmd shim.
    #[cfg(windows)]
    std::fs::write(repo.join("node_modules/.bin/cypress.cmd"), "@node \"%~dp0\\..\\cypress\\bin\\cypress\" %*\r\n")
        .unwrap();
    let (_, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    cx.update(|_, cx| runs.update(cx, |r, cx| r.run_npm_script(&repo, "test", false, cx)));
    let done =
        pump_until(cx, 60, |cx| cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.ended.is_some())));
    assert!(done);
    if crate::lang::typescript::npm_cli(&*snout_host::local(), &node::discover(&*snout_host::local())[0]).is_none() {
        println!("cypress script: no npm beside Node");
        return;
    }
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        let run = s.playwright.as_ref().unwrap_or_else(|| panic!("the Tests window follows it: {}", s.console_text()));
        assert_eq!(run.runner, Some(Runner::Cypress));
        assert_eq!(run.counts().total, 3, "{}", s.console_text());
    });
    let args = args_of(&repo, Runner::Cypress);
    assert!(args.iter().any(|a| a == "--reporter"), "{args:?}");
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn a_cypress_package_without_the_app_it_downloads_needs_it() {
    use crate::playwright::setup::{Need, cypress_need};
    let host = snout_host::local();
    if host.info().var("CYPRESS_RUN_BINARY").is_some_and(|v| !v.is_empty()) {
        println!("cypress app: skipped; CYPRESS_RUN_BINARY names an app");
        return;
    }
    let repo = scratch_dir("jstest-cypress-app");
    let cache = scratch_dir("jstest-cypress-cache");
    // A package in a folder, its packages installed by a package manager that ran no install scripts.
    suite_package(&repo.join("e2e"), Runner::Cypress);
    let need = Need::CypressApp { version: "13.6.4".into(), dir: Some(repo.join("e2e")) };
    assert_eq!(cypress_need(&*host, &repo, &cache), Some(need));
    // Cypress downloaded its app: nothing more.
    let app = crate::cypress::app_file(&*host, &cache, "13.6.4");
    std::fs::create_dir_all(app.parent().unwrap()).unwrap();
    std::fs::write(&app, "").unwrap();
    assert_eq!(cypress_need(&*host, &repo, &cache), None);
    // A relative cache folder is the package's, as Cypress reads it from where it runs.
    let app = crate::cypress::app_file(&*host, &repo.join("e2e/.cypress-cache"), "13.6.4");
    std::fs::create_dir_all(app.parent().unwrap()).unwrap();
    std::fs::write(&app, "").unwrap();
    assert_eq!(cypress_need(&*host, &repo, Path::new(".cypress-cache")), None);
    // The project's own package; and before its packages are installed, those come first.
    let own = scratch_dir("jstest-cypress-app-own");
    suite_package(&own, Runner::Cypress);
    assert_eq!(
        cypress_need(&*host, &own, &cache.join("empty")),
        Some(Need::CypressApp { version: "13.6.4".into(), dir: None })
    );
    std::fs::remove_dir_all(own.join("node_modules")).unwrap();
    assert_eq!(cypress_need(&*host, &own, &cache.join("empty")), None);
    // A pre-release build keeps its app under another name: not asked for.
    suite_package(&own, Runner::Cypress);
    write(&own, "node_modules/cypress/package.json", r#"{ "version": "13.7.0", "buildInfo": { "stable": false } }"#);
    assert_eq!(cypress_need(&*host, &own, &cache.join("empty")), None);
    for d in [repo, cache, own] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[gpui::test]
fn the_bar_offers_the_cypress_app_and_cypress_installs_it(cx: &mut gpui::TestAppContext) {
    use crate::playwright::setup::Need;
    let host = snout_host::local();
    if node::discover(&*host).is_empty() || host.info().var("CYPRESS_RUN_BINARY").is_some_and(|v| !v.is_empty()) {
        println!("cypress app bar: skipped; needs Node, and no CYPRESS_RUN_BINARY");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-app-bar");
    suite_package(&repo, Runner::Cypress);
    // A version no machine has the app of.
    write(
        &repo,
        "node_modules/cypress/package.json",
        r#"{ "version": "99.0.0", "bin": { "cypress": "bin/cypress" } }"#,
    );
    let (_, ws, cx) = open(cx, with_repo(&repo));
    let (setup, runs) = cx.update(|_, cx| (ws.read(cx).pw_setup.clone(), ws.read(cx).runs.clone()));
    let need = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| setup.read(cx).need.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| setup.read(cx).need.is_some()));
    assert!(found, "the project is looked at");
    assert_eq!(need(cx), Some(Need::CypressApp { version: "99.0.0".into(), dir: None }));
    assert!(cx.debug_bounds("playwright-bar").is_some() && cx.debug_bounds("playwright-install").is_some());
    // The bar's button runs `cypress install` in the Build window.
    cx.update(|_, cx| setup.update(cx, |s, cx| s.install(cx)));
    // The stand-in ends at once: wait for its session, then for the bar to see it end.
    let ended = pump_until(cx, 30, |cx| {
        cx.update(|_, cx| {
            setup.read(cx).installing.is_none() && runs.read(cx).sessions.last().is_some_and(|s| s.ended.is_some())
        })
    });
    assert!(ended, "it runs and ends");
    let id = cx.update(|_, cx| runs.read(cx).sessions.last().unwrap().id);
    cx.update(|_, cx| {
        let s = runs.read(cx).session(id).unwrap();
        let crate::run::Launch::Process(p) = &s.launch else { panic!("a process") };
        assert_eq!(p.place, crate::run::Place::Build);
        assert_eq!(s.ended.as_ref().map(|e| e.outcome), Some(crate::run::Outcome::Success), "{}", s.console_text());
        assert!(setup.read(cx).error.is_none());
    });
    assert_eq!(args_of(&repo, Runner::Cypress), ["install"]);
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_cypress_run_without_the_app_did_not_start(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress no app: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-no-app");
    suite_package(&repo, Runner::Cypress);
    let (_, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    assert!(pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).cypress_suite(cx).is_some())));
    let run_all = |cx: &mut gpui::VisualTestContext| {
        let before = cx.update(|_, cx| runs.read(cx).sessions.last().map_or(0, |s| s.id));
        cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::All, cx)));
        pump_until(cx, 30, |cx| {
            cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.id > before && s.ended.is_some()))
        })
    };
    // A run that ran its tests started, failures or not.
    assert!(run_all(cx), "the run ends");
    assert!(!cx.update(|_, cx| tests.read(cx).did_not_start(cx)));
    // Without the Cypress app, Cypress stops before any spec: no tests, so no "Passed".
    let env = crate::run::config::Environment {
        name: "no app".into(),
        vars: [("FAKE_CYPRESS_NO_APP".to_owned(), "1".to_owned())].into_iter().collect(),
        ..Default::default()
    };
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_environments(vec![env], Some("no app".into()), cx)));
    assert!(run_all(cx), "the run without the app ends");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        let run = s.playwright.as_ref().unwrap();
        assert_eq!(run.cypress.problems, [crate::cypress::Problem::NoBinary], "{}", s.console_text());
        assert_eq!(run.counts().total, 0);
        assert!(tests.read(cx).did_not_start(cx), "it did not start");
        // An agent asking getTestResults reads the same, not 0 failed.
        let host = snout_host::local();
        let answer = crate::claude_ide::capabilities::run::test_run_results(&*host, s, run);
        assert_eq!(answer["didNotStart"], true, "{answer}");
        assert_eq!(answer["problems"][0]["title"], "The Cypress app is not installed", "{answer}");
    });
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_cypress_run_stopped_by_hand_says_stopped(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress stopped: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-stopped");
    suite_package(&repo, Runner::Cypress);
    let (_, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    assert!(pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).cypress_suite(cx).is_some())));
    // Cypress waits before its first spec; Stop then.
    let env = crate::run::config::Environment {
        name: "slow".into(),
        vars: [("FAKE_CYPRESS_SLOW".to_owned(), "1".to_owned())].into_iter().collect(),
        ..Default::default()
    };
    cx.update(|_, cx| runs.update(cx, |r, cx| r.set_environments(vec![env], Some("slow".into()), cx)));
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::All, cx)));
    let waiting = pump_until(cx, 30, |cx| {
        cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.console_text().contains("Opening Cypress")))
    });
    assert!(waiting, "the run is waiting");
    assert!(!cx.update(|_, cx| tests.read(cx).stopped(cx)), "not stopped while it runs");
    // Before its first test, the Tests window says what is starting.
    assert_eq!(cx.update(|_, cx| tests.read(cx).running_title(cx)).as_deref(), Some("Cypress"));
    cx.update(|_, cx| tests.update(cx, |t, cx| t.stop(cx)));
    let ended =
        pump_until(cx, 30, |cx| cx.update(|_, cx| runs.read(cx).sessions.last().is_some_and(|s| s.ended.is_some())));
    assert!(ended, "the run ends");
    cx.update(|_, cx| {
        let t = tests.read(cx);
        assert_eq!(t.run(cx).unwrap().counts().total, 0);
        assert!(t.stopped(cx), "a run stopped by hand is stopped, not passed");
        assert_eq!(t.running_title(cx), None, "nothing is starting once it ended");
        assert!(!t.did_not_start(cx), "stopping it is not something going wrong");
        let s = runs.read(cx).sessions.last().unwrap();
        let host = snout_host::local();
        let answer = crate::claude_ide::capabilities::run::test_run_results(&*host, s, s.playwright.as_ref().unwrap());
        assert_eq!((answer["stopped"].clone(), answer["didNotStart"].clone()), (true.into(), false.into()), "{answer}");
    });
    let _ = std::fs::remove_dir_all(repo);
}

/// A file run by an agent goes to that file's runner, not the suite picked in the Tests window.
#[gpui::test]
fn a_file_runs_with_its_own_runner_whichever_suite_is_picked(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("file runner: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-file-runner");
    suite_package(&repo, Runner::Cypress);
    write(
        &repo,
        "package.json",
        r#"{ "name": "shop", "devDependencies": { "cypress": "^13.6.4", "jest": "^29.7.0" } }"#,
    );
    write(&repo, "src/cart.test.js", "test('x', () => {});\n");
    let (_, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    assert!(pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).suites.len() == 2)));
    let jest = cx.update(|_, cx| tests.read(cx).suites.iter().find(|s| s.runner == Runner::Jest).cloned());
    cx.update(|_, cx| tests.update(cx, |t, cx| t.pick_suite(jest, cx)));
    let spec = repo.join("cypress/e2e/login.cy.js");
    let scope = crate::playwright::run::Scope::At { file: spec.clone(), line: None, project: None };
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start_file(spec, scope, cx)));
    let started = pump_until(cx, 30, |cx| cx.update(|_, cx| !runs.read(cx).sessions.is_empty()));
    assert!(started, "a run starts");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        assert_eq!(s.playwright.as_ref().and_then(|r| r.runner), Some(Runner::Cypress), "{}", s.console_text());
    });
    cx.update(|_, cx| tests.update(cx, |t, cx| t.stop(cx)));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_click_on_a_spec_in_the_cypress_window_previews_it_and_a_double_click_runs_it(cx: &mut gpui::TestAppContext) {
    use gpui::{Modifiers, MouseButton};
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress window: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-window");
    suite_package(&repo, Runner::Cypress);
    let (_model, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).cypress_suite(cx).is_some()));
    assert!(found, "the package's specs are found");
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_tool(crate::workspace::Tool::Cypress, w, cx)));
    let drawn = pump_until(cx, 10, |cx| {
        cx.update(|w, _| w.refresh());
        cx.debug_bounds("cypress-spec-0").is_some()
    });
    assert!(drawn, "the Cypress window lists the specs");
    let row = cx.debug_bounds("cypress-spec-0").unwrap().center();
    let sessions = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| runs.read(cx).sessions.len());
    // One click shows the spec in the preview tab, and runs nothing; the next spec takes its tab.
    let (cart, login) = (repo.join("cypress/e2e/cart.cy.js"), repo.join("cypress/e2e/login.cy.js"));
    let other = cx.debug_bounds("cypress-spec-1").expect("the second spec is listed").center();
    cx.simulate_click(other, Modifiers::none());
    cx.run_until_parked();
    let shown = editor_of(&ws, &login, cx).expect("one click opens the spec");
    cx.update(|_, cx| assert!(shown.read(cx).preview, "in the preview tab"));
    cx.simulate_click(row, Modifiers::none());
    cx.run_until_parked();
    assert!(editor_of(&ws, &cart, cx).is_some(), "the next spec opens");
    let marked = cx.update(|_, cx| ws.read(cx).cypress.read(cx).active.clone());
    assert_eq!(marked.as_deref(), Some(cart.as_path()), "the spec in front is marked in the Cypress window");
    assert!(editor_of(&ws, &login, cx).is_none(), "in the first one's tab");
    assert_eq!(sessions(cx), 0, "one click runs nothing");
    // The second click of a double click, where the first was: the spec runs alone.
    let row = cx.debug_bounds("cypress-spec-0").expect("the row is still drawn").center();
    cx.simulate_event(gpui::MouseDownEvent {
        position: row,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        position: row,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    let started = pump_until(cx, 10, |cx| cx.update(|_, cx| !runs.read(cx).sessions.is_empty()));
    assert!(started, "a double click runs the spec");
    let ended = pump_until(cx, 30, |cx| cx.update(|_, cx| runs.read(cx).sessions.iter().all(|s| s.ended.is_some())));
    assert!(ended, "the run ends");
    let args = args_of(&repo, Runner::Cypress);
    let at = args.iter().position(|a| a == "--spec").map(|i| args[i + 1].clone());
    assert_eq!(at.as_deref(), Some("cypress/e2e/cart.cy.js"), "{args:?}");
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn run_in_the_title_bar_runs_the_spec_in_front_else_all_the_specs(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress title bar run: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-title-run");
    suite_package(&repo, Runner::Cypress);
    // As `npm init` leaves it: its only script fails, and is no configuration.
    let json = r#"{ "name": "shop", "devDependencies": { "cypress": "^13.6.4" }, "scripts": { "test": "echo \"Error: no test specified\" && exit 1" } }"#;
    write(&repo, "package.json", json);
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| {
        cx.update(|_, cx| {
            tests.read(cx).cypress_suite(cx).is_some()
                && crate::project_model::project_java_known(&repo, cx) == Some(false)
        })
    });
    assert!(found, "the specs are found, and the project has no Java");
    cx.update(|_, cx| assert!(runs.read(cx).selected_config().is_none(), "the title bar shows Current File"));
    let ended_after = |before: usize, cx: &mut gpui::VisualTestContext| {
        pump_until(cx, 30, |cx| {
            cx.update(|_, cx| {
                let r = runs.read(cx);
                r.sessions.len() > before && r.sessions.iter().all(|s| s.ended.is_some())
            })
        })
    };
    let spec_arg = |repo: &Path| {
        let args = args_of(repo, Runner::Cypress);
        args.iter().position(|a| a == "--spec").map(|i| args[i + 1].clone())
    };
    // Nothing to run in front: all the specs.
    act(&model, cx, Action::OpenFile(repo.join("README.md"), None));
    let before = cx.update(|_, cx| runs.read(cx).sessions.len());
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.run_selected(false, w, cx)));
    assert!(ended_after(before, cx), "Run runs the specs");
    cx.update(|_, cx| {
        let s = runs.read(cx).sessions.last().unwrap();
        assert_eq!(s.playwright.as_ref().unwrap().runner, Some(Runner::Cypress), "{}", s.console_text());
    });
    assert_eq!(spec_arg(&repo), None, "all of them");
    // A spec in front: that spec.
    let file = repo.join("cypress/e2e/cart.cy.js");
    act(&model, cx, Action::OpenFile(file.clone(), None));
    let editor = editor_of(&ws, &file, cx).expect("the spec opens");
    assert!(pump_until(cx, 10, |cx| cx.update(|_, cx| editor.read(cx).runnables.is_some())));
    let before = cx.update(|_, cx| runs.read(cx).sessions.len());
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.run_selected(false, w, cx)));
    assert!(ended_after(before, cx), "Run runs the spec");
    assert_eq!(spec_arg(&repo).as_deref(), Some("cypress/e2e/cart.cy.js"));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_fix_that_installs_the_cypress_app_runs_the_specs_again(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("cypress install fix: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-install-fix");
    suite_package(&repo, Runner::Cypress);
    let (_model, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).cypress_suite(cx).is_some()));
    assert!(found, "the package's specs are found");
    // The newest Cypress run: a rerun takes the place of the run it repeats, as a new session.
    let cypress_run = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let r = runs.read(cx);
            r.sessions
                .iter()
                .filter(|s| s.playwright.as_ref().is_some_and(|p| p.runner == Some(Runner::Cypress)))
                .map(|s| s.id)
                .max()
        })
    };
    let all_ended =
        |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| runs.read(cx).sessions.iter().all(|s| s.ended.is_some()));
    cx.update(|_, cx| tests.update(cx, |t, cx| t.start(crate::playwright::run::Scope::All, cx)));
    assert!(pump_until(cx, 30, |cx| cypress_run(cx).is_some() && all_ended(cx)), "the first run ends");
    let first = cypress_run(cx).unwrap();
    // `cypress install` that goes well; anything else runs the specs as before.
    let fake = fixtures().join("fake-cypress.js");
    let wrapper = format!(
        "#!/usr/bin/env node\nif (process.argv[2] === 'install') {{\n  console.log('Cypress installed');\n  process.exit(0);\n}}\nrequire({:?});\n",
        fake.display().to_string()
    );
    write(&repo, "node_modules/cypress/bin/cypress", &wrapper);
    cx.update(|_, cx| tests.update(cx, |t, cx| t.fix(crate::cypress::Fix::InstallBinary, cx)));
    let installed = pump_until(cx, 30, |cx| {
        cx.update(|_, cx| {
            runs.read(cx).sessions.iter().any(|s| {
                s.place() == crate::run::Place::Build
                    && s.ended.as_ref().is_some_and(|e| e.outcome == crate::run::Outcome::Success)
            })
        })
    });
    assert!(installed, "the install runs and goes well");
    let again = pump_until(cx, 30, |cx| cypress_run(cx).is_some_and(|id| id > first) && all_ended(cx));
    assert!(again, "the specs run again once the app is installed");
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn open_cypress_again_brings_the_open_app_forward(cx: &mut gpui::TestAppContext) {
    if node::discover(&*snout_host::local()).is_empty() {
        println!("open cypress again: skipped; needs Node");
        return;
    }
    cx.executor().allow_parking();
    let repo = crate::tests::demo_repo("jstest-cypress-open-again");
    suite_package(&repo, Runner::Cypress);
    // `cypress open` stays open, as the app does until it is closed.
    let fake = fixtures().join("fake-cypress.js");
    let wrapper = format!(
        "#!/usr/bin/env node\nif (process.argv[2] === 'open') {{\n  console.log('Cypress opened');\n  setTimeout(() => {{}}, 60000);\n}} else {{\n  require({:?});\n}}\n",
        fake.display().to_string()
    );
    write(&repo, "node_modules/cypress/bin/cypress", &wrapper);
    let (_model, ws, cx) = open(cx, with_repo(&repo));
    let runs = cx.update(|_, cx| ws.read(cx).runs.clone());
    let tests = cx.update(|_, cx| ws.read(cx).pw_tests.clone());
    let found = pump_until(cx, 10, |cx| cx.update(|_, cx| tests.read(cx).cypress_suite(cx).is_some()));
    assert!(found, "the package's specs are found");
    let open_apps = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            runs.read(cx)
                .sessions
                .iter()
                .filter(|s| s.running() && s.title == ts!("cypress-open-cypress"))
                .map(|s| s.id)
                .collect::<Vec<_>>()
        })
    };
    cx.update(|_, cx| tests.update(cx, |t, cx| t.open_cypress(cx)));
    assert!(pump_until(cx, 10, |cx| open_apps(cx).len() == 1), "the app opens");
    let first = open_apps(cx)[0];
    cx.update(|_, cx| tests.update(cx, |t, cx| t.open_cypress(cx)));
    cx.run_until_parked();
    assert_eq!(open_apps(cx), [first], "the open app stays the only one");
    cx.update(|_, cx| {
        assert_eq!(runs.read(cx).selected.get(&crate::run::Place::Run), Some(&first), "its tab is in front");
    });
    cx.update(|_, cx| runs.update(cx, |r, cx| r.stop(first, cx)));
    assert!(pump_until(cx, 10, |cx| open_apps(cx).is_empty()), "it stops");
    let _ = std::fs::remove_dir_all(repo);
}
