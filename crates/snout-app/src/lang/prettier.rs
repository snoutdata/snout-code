//! Reformat with the project's own Prettier: a project that formats its code with Prettier
//! (a Prettier configuration, or `prettier` in `package.json`) and has it installed gets its
//! files reformatted exactly as `prettier --write` would, with its configuration, its
//! plugins (organize imports, Tailwind class order) and its `.prettierignore`. Prettier
//! runs on the project's Node, the text in through stdin and back through stdout, so
//! nothing is written to disk and the editor applies the change as one undoable edit.

use std::path::{Path, PathBuf};

use snout_host::{Cmd, Host};

/// The files that configure Prettier, as Prettier looks for them.
const CONFIG_FILES: &[&str] = &[
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.json5",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    ".prettierrc.toml",
    ".prettierrc.js",
    ".prettierrc.cjs",
    ".prettierrc.mjs",
    ".prettierrc.ts",
    ".prettierrc.cts",
    ".prettierrc.mts",
    "prettier.config.js",
    "prettier.config.cjs",
    "prettier.config.mjs",
    "prettier.config.ts",
    "prettier.config.cts",
    "prettier.config.mts",
];

/// The project's Prettier, for one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prettier {
    /// The folder of the configuration (or of the `package.json` that names Prettier):
    /// Prettier runs there, so its plugins resolve as they do on the command line.
    pub root: PathBuf,
    /// The installed package, `node_modules/prettier`.
    pub package: PathBuf,
}

/// The folders from `file`'s up to `stop` (or the file system's root), nearest first.
fn folders<'a>(file: &'a Path, stop: Option<&'a Path>) -> impl Iterator<Item = &'a Path> {
    let mut done = false;
    file.ancestors().skip(1).take_while(move |d| {
        if done || d.components().any(|c| c.as_os_str() == "node_modules") {
            return false;
        }
        done = stop.is_some_and(|s| *d == s);
        true
    })
}

/// The Prettier that formats `file`, when its project uses Prettier and has it installed.
pub fn find(host: &dyn Host, file: &Path, stop: Option<&Path>) -> Option<Prettier> {
    let root = folders(file, stop).find(|d| {
        CONFIG_FILES.iter().any(|f| host.is_file(&d.join(f)))
            || host.read_to_string(&d.join("package.json")).is_ok_and(|p| p.contains("\"prettier\""))
    })?;
    let package = folders(file, None)
        .map(|d| d.join("node_modules").join("prettier"))
        .find(|p| host.is_file(&p.join("package.json")))?;
    Some(Prettier { root: root.to_owned(), package })
}

/// Read by Node with `-e`: the arguments are the file, the package, and the range to
/// format (empty for all of it); the text comes on stdin. It prints the formatted text,
/// or nothing for a file Prettier ignores or has no parser for; a syntax error goes to
/// stderr. Written without double quotes, for Windows' command line.
const SCRIPT: &str = r#"
const [file, pkg, start, end] = process.argv.slice(1);
const path = require('path');
(async () => {
  const chunks = [];
  for await (const c of process.stdin) chunks.push(c);
  const text = Buffer.concat(chunks).toString('utf8');
  const prettier = require(pkg);
  const ignorePath = path.join(process.cwd(), '.prettierignore');
  const info = await prettier.getFileInfo(file, { ignorePath, resolveConfig: true });
  if (info.ignored || !info.inferredParser) return;
  const options = (await prettier.resolveConfig(file, { editorconfig: true })) || {};
  options.filepath = file;
  if (start !== '') { options.rangeStart = +start; options.rangeEnd = +end; }
  process.stdout.write(await prettier.format(text, options));
})().catch((e) => { process.stderr.write(String((e && e.message) || e)); process.exit(1); });
"#;

/// What Prettier made of a file.
#[derive(Debug, PartialEq, Eq)]
pub enum Formatted {
    Text(String),
    /// `.prettierignore` names it, or Prettier has no parser for its kind.
    Skipped,
}

/// Format `text`, the content of `file`, with `prettier` on `node`; `range` (bytes) formats
/// only the statements it touches.
pub fn format(
    host: &dyn Host,
    node: &Path,
    prettier: &Prettier,
    file: &Path,
    text: &str,
    range: Option<std::ops::Range<usize>>,
) -> Result<Formatted, String> {
    // Prettier counts in UTF-16 units, as JavaScript does.
    let units = |byte: usize| text[..byte.min(text.len())].encode_utf16().count().to_string();
    let (start, end) = range.map_or((String::new(), String::new()), |r| (units(r.start), units(r.end)));
    let cmd =
        Cmd::new(node).arg("-e").arg(SCRIPT).arg(file).arg(&prettier.package).arg(start).arg(end).cwd(&prettier.root);
    let out = host.run(&cmd, Some(text.as_bytes())).map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // A syntax error's first line says where; the code frame after it adds nothing here.
        return Err(err.lines().next().unwrap_or("Prettier failed").trim().to_owned());
    }
    let formatted = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(if formatted.is_empty() && !text.is_empty() { Formatted::Skipped } else { Formatted::Text(formatted) })
}

/// The one replacement that turns `before` into `after`: the bytes that differ, between
/// what both start and end with (on character boundaries).
pub fn change(before: &str, after: &str) -> Option<(std::ops::Range<usize>, String)> {
    if before == after {
        return None;
    }
    let mut head = before.bytes().zip(after.bytes()).take_while(|(a, b)| a == b).count();
    while !before.is_char_boundary(head) || !after.is_char_boundary(head) {
        head -= 1;
    }
    let room = before.len().min(after.len()) - head;
    let mut tail = before.bytes().rev().zip(after.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    while !before.is_char_boundary(before.len() - tail) || !after.is_char_boundary(after.len() - tail) {
        tail -= 1;
    }
    Some((head..before.len() - tail, after[head..after.len() - tail].to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_what_differs_between_the_common_ends() {
        assert_eq!(change("abc", "abc"), None);
        assert_eq!(change("let a = 1", "let a = 1;"), Some((9..9, ";".into())));
        assert_eq!(change("a  b", "a b"), Some((2..3, String::new())));
        assert_eq!(change("x \"é\" y", "x 'é' y"), Some((2..6, "'é'".into())));
        assert_eq!(change("ab", "aab"), Some((1..1, "a".into())));
    }

    #[test]
    fn a_project_uses_prettier_with_a_configuration_and_the_package() {
        let host = snout_host::local();
        let dir = std::env::temp_dir().join(format!("snout-prettier-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("src/app/a.ts");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        std::fs::write(dir.join("package.json"), "{}").unwrap();
        assert_eq!(find(&*host, &file, Some(&dir)), None, "no configuration");
        std::fs::write(dir.join(".prettierrc"), "{}").unwrap();
        assert_eq!(find(&*host, &file, Some(&dir)), None, "not installed");
        std::fs::create_dir_all(dir.join("node_modules/prettier")).unwrap();
        std::fs::write(dir.join("node_modules/prettier/package.json"), "{}").unwrap();
        let found = find(&*host, &file, Some(&dir)).unwrap();
        assert_eq!((found.root, found.package), (dir.clone(), dir.join("node_modules/prettier")));
        std::fs::remove_file(dir.join(".prettierrc")).unwrap();
        std::fs::write(dir.join("package.json"), r#"{ "devDependencies": { "prettier": "3.3.0" } }"#).unwrap();
        assert!(find(&*host, &file, Some(&dir)).is_some(), "named in package.json");
        let dep = dir.join("node_modules/prettier/index.js");
        assert_eq!(find(&*host, &dep, Some(&dir)), None, "not inside node_modules");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
