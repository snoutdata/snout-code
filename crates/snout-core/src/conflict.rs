//! Conflicts: what Git is in the middle of (a merge, a rebase, a cherry-pick, a revert),
//! the files it could not combine, and resolving them, a clash at a time or a file at once.
//!
//! The sides are named by whose they are, not by Git's `ours` and `theirs`: **yours** is
//! the work of your own that is being combined, **incoming** what it is combined with. In
//! a merge yours is the checked-out branch; in a rebase it is the commit being replayed
//! (Git's `theirs`); when re-applying stashed changes, the stash (Git's `theirs` too).

use serde::Serialize;

use crate::git::run_no_editor;
use crate::{Error, Repo, Result};

/// What Git is in the middle of, stopped for you to resolve conflicts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Operation {
    /// A merge (a pull merges too): `incoming` is what is merged in, as Git named it.
    Merge {
        incoming: Option<String>,
    },
    /// A rebase of `branch` onto `onto`, at commit `step.0` of `step.1`.
    Rebase {
        branch: Option<String>,
        onto: Option<String>,
        step: Option<(u32, u32)>,
    },
    CherryPick,
    Revert,
}

/// Whether "yours" is Git's `theirs` side while `op` is under way: in a rebase, and when no
/// operation is (the conflicts come from re-applying stashed changes).
pub fn yours_is_theirs(op: Option<&Operation>) -> bool {
    matches!(op, None | Some(Operation::Rebase { .. }))
}

/// What a pull, a merge, a rebase or a continue did: Git's output, and whether it stopped
/// with conflicts left in the working tree for you to resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Combined {
    pub output: String,
    pub conflicts: bool,
}

/// A side of a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Yours,
    Incoming,
}

/// How one clash is resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    Yours,
    Incoming,
    /// Both: yours, then incoming.
    YoursThenIncoming,
    /// Both: incoming, then yours.
    IncomingThenYours,
}

/// A place where the two sides changed the same lines differently.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Clash {
    /// The lines on each side, each with its line ending.
    pub yours: String,
    pub incoming: String,
    /// The lines as they were before either side changed them, when Git wrote them
    /// (`merge.conflictStyle` `diff3` or `zdiff3`).
    pub base: Option<String>,
}

impl Clash {
    pub fn resolved(&self, pick: Pick) -> String {
        match pick {
            Pick::Yours => self.yours.clone(),
            Pick::Incoming => self.incoming.clone(),
            Pick::YoursThenIncoming => joined(&self.yours, &self.incoming),
            Pick::IncomingThenYours => joined(&self.incoming, &self.yours),
        }
    }
}

/// `a` then `b`, `a` given a line ending if its last line has none.
fn joined(a: &str, b: &str) -> String {
    let mut s = a.to_owned();
    if !s.is_empty() && !s.ends_with('\n') && !b.is_empty() {
        s.push_str(if a.contains("\r\n") { "\r\n" } else { "\n" });
    }
    s.push_str(b);
    s
}

/// A run of a conflicted file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Chunk {
    /// Lines both sides agree on.
    Same(String),
    Clash(Clash),
}

/// A conflicted file's text, split at the markers Git wrote into it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Merged {
    pub chunks: Vec<Chunk>,
}

impl Merged {
    /// Split `text` at its conflict markers. `yours_is_theirs` says which side is yours
    /// (see [`yours_is_theirs`]). Markers left open run to the end as they are.
    pub fn parse(text: &str, yours_is_theirs: bool) -> Self {
        enum At {
            Same,
            Ours,
            Base,
            Theirs,
        }
        let marker = |line: &str, sign: char| {
            let line = line.trim_end_matches(['\r', '\n']);
            let rest = line.strip_prefix(&sign.to_string().repeat(7));
            // `=======` stands alone; the others may name their side after a space.
            rest.is_some_and(|r| r.is_empty() || (sign != '=' && r.starts_with(' ')))
        };
        let mut chunks = Vec::new();
        let (mut same, mut ours, mut base, mut theirs, mut raw) =
            (String::new(), String::new(), None::<String>, String::new(), String::new());
        let mut at = At::Same;
        for line in text.split_inclusive('\n') {
            match at {
                At::Same if marker(line, '<') => {
                    if !same.is_empty() {
                        chunks.push(Chunk::Same(std::mem::take(&mut same)));
                    }
                    raw = line.to_owned();
                    at = At::Ours;
                }
                At::Same => same.push_str(line),
                At::Ours | At::Base if marker(line, '=') => {
                    raw.push_str(line);
                    at = At::Theirs;
                }
                At::Ours if marker(line, '|') => {
                    raw.push_str(line);
                    base = Some(String::new());
                    at = At::Base;
                }
                At::Ours => {
                    raw.push_str(line);
                    ours.push_str(line);
                }
                At::Base => {
                    raw.push_str(line);
                    base.get_or_insert_default().push_str(line);
                }
                At::Theirs if marker(line, '>') => {
                    let (ours, theirs) = (std::mem::take(&mut ours), std::mem::take(&mut theirs));
                    let (yours, incoming) = if yours_is_theirs { (theirs, ours) } else { (ours, theirs) };
                    chunks.push(Chunk::Clash(Clash { yours, incoming, base: base.take() }));
                    raw.clear();
                    at = At::Same;
                }
                At::Theirs => {
                    raw.push_str(line);
                    theirs.push_str(line);
                }
            }
        }
        if !matches!(at, At::Same) {
            same.push_str(&raw);
        }
        if !same.is_empty() {
            chunks.push(Chunk::Same(same));
        }
        Self { chunks }
    }

    /// How many clashes there are.
    pub fn clashes(&self) -> usize {
        self.chunks.iter().filter(|c| matches!(c, Chunk::Clash(_))).count()
    }

    /// The file with each clash resolved as `picks` says, in order; none while one is not.
    pub fn resolved(&self, picks: &[Option<Pick>]) -> Option<String> {
        let mut picks = picks.iter();
        let mut text = String::new();
        for chunk in &self.chunks {
            match chunk {
                Chunk::Same(s) => text.push_str(s),
                Chunk::Clash(c) => text.push_str(&c.resolved((*picks.next()?)?)),
            }
        }
        Some(text)
    }
}

/// A conflicted file as the conflict solver shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictFile {
    pub path: String,
    /// Whether the file is there on each side; a side that deleted it has none.
    pub in_base: bool,
    pub in_yours: bool,
    pub in_incoming: bool,
    /// The working file split at its markers; none when it is not text, or not there.
    pub merged: Option<Merged>,
}

impl ConflictFile {
    /// Whether the file can be resolved a clash at a time.
    pub fn has_clashes(&self) -> bool {
        self.merged.as_ref().is_some_and(|m| m.clashes() > 0)
    }
}

/// Files over this are resolved a side at a time, not a clash at a time.
const MAX_TEXT: usize = 4 * 1024 * 1024;

impl Repo {
    /// What Git is in the middle of, if anything.
    pub fn operation(&self) -> Result<Option<Operation>> {
        let names = ["MERGE_HEAD", "rebase-merge", "rebase-apply", "CHERRY_PICK_HEAD", "REVERT_HEAD", "MERGE_MSG"];
        let mut args = vec!["rev-parse"];
        for n in names {
            args.extend(["--git-path", n]);
        }
        let out = self.git(&args)?.stdout_str();
        let paths: Vec<std::path::PathBuf> = out.lines().map(|l| self.root().join(l.trim())).collect();
        if paths.len() != names.len() {
            return Ok(None);
        }
        let host = self.host();
        let read = |p: &std::path::Path| host.read_to_string(p).ok().map(|s| s.trim().to_owned());
        if host.exists(&paths[1]) || host.exists(&paths[2]) {
            let dir = if host.exists(&paths[1]) { &paths[1] } else { &paths[2] };
            let at = |name: &str| read(&dir.join(name));
            let branch = at("head-name").map(|h| h.strip_prefix("refs/heads/").unwrap_or(&h).to_owned());
            let onto = at("onto").map(|id| self.name_of(&id));
            let num = |name: &str| at(name).and_then(|n| n.parse::<u32>().ok());
            let step = match (num("msgnum").or_else(|| num("next")), num("end").or_else(|| num("last"))) {
                (Some(a), Some(b)) if b > 0 => Some((a.min(b), b)),
                _ => None,
            };
            return Ok(Some(Operation::Rebase { branch, onto, step }));
        }
        if host.exists(&paths[0]) {
            let incoming = read(&paths[5]).and_then(|m| merged_name(m.lines().next().unwrap_or_default()));
            return Ok(Some(Operation::Merge { incoming }));
        }
        if host.exists(&paths[3]) {
            return Ok(Some(Operation::CherryPick));
        }
        if host.exists(&paths[4]) {
            return Ok(Some(Operation::Revert));
        }
        Ok(None)
    }

    /// A branch's name for commit `id`, else its short id.
    fn name_of(&self, id: &str) -> String {
        let refs = self
            .git_raw(&["for-each-ref", "--points-at", id, "--format=%(refname)", "refs/remotes", "refs/heads"])
            .map(|o| o.stdout_str())
            .unwrap_or_default();
        let short =
            |r: &str| r.strip_prefix("refs/remotes/").or_else(|| r.strip_prefix("refs/heads/")).unwrap_or(r).to_owned();
        // A remote branch first: a pull rebases onto the upstream.
        refs.lines()
            .find(|r| r.starts_with("refs/remotes/") && !r.ends_with("/HEAD"))
            .or_else(|| refs.lines().next())
            .map(short)
            .unwrap_or_else(|| id.chars().take(7).collect())
    }

    /// The conflicted file at `path` (relative to the root), read for the conflict solver.
    pub fn conflict_file(&self, path: &str) -> Result<ConflictFile> {
        let staged = self.git(&["ls-files", "-u", "-z", "--", path])?.stdout_str();
        let mut stages = [false; 3];
        for rec in staged.split('\0').filter(|r| !r.is_empty()) {
            // <mode> <object> <stage>\t<path>
            if let Some(n) =
                rec.split('\t').next().and_then(|m| m.split(' ').nth(2)).and_then(|s| s.parse::<usize>().ok())
                && (1..=3).contains(&n)
            {
                stages[n - 1] = true;
            }
        }
        let flip = yours_is_theirs(self.operation()?.as_ref());
        let (in_yours, in_incoming) = if flip { (stages[2], stages[1]) } else { (stages[1], stages[2]) };
        let full = self.root().join(path);
        let merged = match self.host().metadata(&full) {
            Ok(m) if m.is_file() && (m.len as usize) <= MAX_TEXT => {
                let bytes = self.host().read(&full)?;
                if bytes.contains(&0) {
                    None
                } else {
                    String::from_utf8(bytes).ok().map(|text| Merged::parse(&text, flip))
                }
            }
            _ => None,
        };
        Ok(ConflictFile { path: path.to_owned(), in_base: stages[0], in_yours, in_incoming, merged })
    }

    /// Write `text` as the resolved file at `path` and mark it resolved.
    pub fn resolve_with(&self, path: &str, text: &str) -> Result<()> {
        self.host().write(&self.root().join(path), text.as_bytes())?;
        self.mark_resolved(path)
    }

    /// Resolve the file at `path` as one side has it whole: that side's file, or the file
    /// deleted when that side deleted it.
    pub fn resolve_side(&self, path: &str, side: Side) -> Result<()> {
        let file = self.conflict_file(path)?;
        let there = match side {
            Side::Yours => file.in_yours,
            Side::Incoming => file.in_incoming,
        };
        if !there {
            self.git(&["rm", "-q", "--", path])?;
            return self.unstage_if_nothing_under_way(path);
        }
        let flip = yours_is_theirs(self.operation()?.as_ref());
        let git_side = match (side, flip) {
            (Side::Yours, false) | (Side::Incoming, true) => "--ours",
            _ => "--theirs",
        };
        self.git(&["checkout", git_side, "--", path])?;
        self.mark_resolved(path)
    }

    /// Tell Git the file at `path` is resolved, as it is in the working tree. With nothing
    /// under way (the conflict came from re-applying stashed changes) it is left unstaged
    /// again, as your changes were before.
    pub fn mark_resolved(&self, path: &str) -> Result<()> {
        if self.host().exists(&self.root().join(path)) {
            self.git(&["add", "--", path])?;
        } else {
            self.git(&["rm", "-q", "--cached", "--ignore-unmatch", "--", path])?;
        }
        self.unstage_if_nothing_under_way(path)
    }

    /// With nothing under way (the conflict came from re-applying stashed changes), leave
    /// `path` resolved but unstaged, as your changes were before.
    fn unstage_if_nothing_under_way(&self, path: &str) -> Result<()> {
        if self.operation()?.is_none() && self.has_head()? {
            self.git(&["reset", "-q", "--", path])?;
        }
        Ok(())
    }

    /// Go on with what Git is in the middle of, now its conflicts are resolved: commit the
    /// merge, or carry on rebasing (which may stop again at a later commit).
    pub fn continue_operation(&self) -> Result<Combined> {
        let args: &[&str] = match self.operation()? {
            Some(Operation::Merge { .. }) => &["commit", "--no-edit"],
            Some(Operation::Rebase { .. }) => &["rebase", "--continue"],
            Some(Operation::CherryPick) => &["cherry-pick", "--continue"],
            Some(Operation::Revert) => &["revert", "--continue"],
            None => return Err(Error::Invalid("Nothing is under way to continue.".into())),
        };
        self.stopped_or_done(args)
    }

    /// Leave this commit of a rebase out and go on with the next.
    pub fn skip_commit(&self) -> Result<Combined> {
        match self.operation()? {
            Some(Operation::Rebase { .. }) => self.stopped_or_done(&["rebase", "--skip"]),
            Some(Operation::CherryPick) => self.stopped_or_done(&["cherry-pick", "--skip"]),
            _ => Err(Error::Invalid("Only a rebase or a cherry-pick skips a commit.".into())),
        }
    }

    /// Undo what Git is in the middle of: the branch and files go back to how they were.
    pub fn abort_operation(&self) -> Result<String> {
        let args: &[&str] = match self.operation()? {
            Some(Operation::Merge { .. }) => &["merge", "--abort"],
            Some(Operation::Rebase { .. }) => &["rebase", "--abort"],
            Some(Operation::CherryPick) => &["cherry-pick", "--abort"],
            Some(Operation::Revert) => &["revert", "--abort"],
            None => return Err(Error::Invalid("Nothing is under way to abort.".into())),
        };
        Ok(self.git(args)?.text())
    }

    /// Run `args`, which may stop on conflicts: that is no error, but [`Combined::conflicts`].
    /// A failure with no file conflicted (a commit hook that refused, a rebase step left
    /// empty) stays an error, so its reason shows, even while an operation is under way.
    pub(crate) fn stopped_or_done(&self, args: &[&str]) -> Result<Combined> {
        let out = run_no_editor(&**self.host(), self.root(), args)?;
        let output = out.text();
        let conflicts = self.status()?.files.iter().any(|f| f.conflicted);
        if out.success {
            // Changes stashed by --autostash that clash with what came in.
            let conflicts = conflicts || output.contains("Applying autostash resulted in conflicts");
            return Ok(Combined { output, conflicts });
        }
        if conflicts {
            return Ok(Combined { output, conflicts: true });
        }
        Err(Error::Git { args: args.join(" "), message: output })
    }
}

/// What a merge message names as merged in: `origin/main` from
/// `Merge remote-tracking branch 'origin/main'`, `main` from `Merge branch 'main' of …`.
fn merged_name(line: &str) -> Option<String> {
    let start = line.find('\'')? + 1;
    let len = line[start..].find('\'')?;
    Some(line[start..start + len].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_run as run;
    use std::fs;
    use std::path::{Path, PathBuf};

    const MARKED: &str = "a\n<<<<<<< HEAD\nmine\n=======\ntheirs\nmore\n>>>>>>> other\nb\n";

    #[test]
    fn splits_at_the_markers_and_names_the_sides() {
        let m = Merged::parse(MARKED, false);
        assert_eq!(m.clashes(), 1);
        assert_eq!(m.chunks[0], Chunk::Same("a\n".into()));
        let Chunk::Clash(c) = &m.chunks[1] else { panic!() };
        assert_eq!((c.yours.as_str(), c.incoming.as_str(), c.base.as_deref()), ("mine\n", "theirs\nmore\n", None));
        assert_eq!(m.chunks[2], Chunk::Same("b\n".into()));
        // In a rebase the commit replayed is yours: Git's theirs.
        let Chunk::Clash(c) = &Merged::parse(MARKED, true).chunks[1] else { panic!() };
        assert_eq!(c.yours, "theirs\nmore\n");
    }

    #[test]
    fn reads_the_base_of_diff3_and_keeps_line_endings() {
        let text = "<<<<<<< ours\r\nx\r\n||||||| base\r\no\r\n=======\r\ny\r\n>>>>>>> theirs\r\n";
        let m = Merged::parse(text, false);
        let Chunk::Clash(c) = &m.chunks[0] else { panic!() };
        assert_eq!(c.base.as_deref(), Some("o\r\n"));
        assert_eq!(m.resolved(&[Some(Pick::YoursThenIncoming)]).unwrap(), "x\r\ny\r\n");
    }

    #[test]
    fn resolves_only_once_every_clash_is_picked() {
        let text = format!("{MARKED}{MARKED}");
        let m = Merged::parse(&text, false);
        assert_eq!(m.clashes(), 2);
        assert_eq!(m.resolved(&[Some(Pick::Yours), None]), None);
        assert_eq!(
            m.resolved(&[Some(Pick::Yours), Some(Pick::IncomingThenYours)]).unwrap(),
            "a\nmine\nb\na\ntheirs\nmore\nmine\nb\n"
        );
    }

    #[test]
    fn text_that_only_looks_like_a_marker_stays() {
        // Not a marker: more than seven, a word after with no space, a marker left open.
        let text = "<<<<<<<<\n=======x\n<<<<<<< open\nhalf\n";
        let m = Merged::parse(text, false);
        assert_eq!(m.clashes(), 0);
        assert_eq!(m.resolved(&[]).unwrap(), text);
    }

    #[test]
    fn names_what_a_merge_brings_in() {
        assert_eq!(merged_name("Merge remote-tracking branch 'origin/main'").as_deref(), Some("origin/main"));
        assert_eq!(merged_name("Merge branch 'main' of github.com:o/r").as_deref(), Some("main"));
        assert_eq!(merged_name("Merge commit"), None);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snout-conflict-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn config(dir: &Path) {
        for args in [
            ["config", "user.name", "T"],
            ["config", "user.email", "t@example.com"],
            ["config", "commit.gpgsign", "false"],
            ["config", "pull.rebase", "false"],
        ] {
            run(dir, &args).unwrap();
        }
    }

    fn commit(repo: &Repo, file: &str, text: &str) {
        fs::write(repo.root().join(file), text).unwrap();
        repo.stage(&[file.into()]).unwrap();
        repo.commit(&format!("edit {file}"), false, &[]).unwrap();
    }

    /// A remote, and two clones of it, `a` and `b`, at its one commit.
    fn remote_and_clones(name: &str) -> (Repo, Repo) {
        let root = scratch(name);
        let remote = root.join("remote.git");
        run(&root, &["init", "-q", "--bare", "-b", "main", &remote.to_string_lossy()]).unwrap();
        let clone = |n: &str| {
            let dir = root.join(n);
            run(&root, &["clone", "-q", &remote.to_string_lossy(), &dir.to_string_lossy()]).unwrap();
            config(&dir);
            run(&dir, &["checkout", "-q", "-B", "main"]).unwrap();
            Repo::open(&snout_host::local(), &dir).unwrap()
        };
        let a = clone("a");
        commit(&a, "f.txt", "one\ntwo\nthree\n");
        run(a.root(), &["push", "-q", "-u", "origin", "main"]).unwrap();
        let b = clone("b");
        run(b.root(), &["branch", "-q", "-u", "origin/main"]).unwrap();
        (a, b)
    }

    fn conflicted(repo: &Repo) -> Vec<String> {
        repo.status().unwrap().files.into_iter().filter(|f| f.conflicted).map(|f| f.path).collect()
    }

    #[test]
    fn a_pull_with_local_changes_stashes_them_and_stops_where_they_clash() {
        for (name, mode) in [("autostash-rebase", crate::PullMode::Rebase), ("autostash-merge", crate::PullMode::Merge)]
        {
            let (a, b) = remote_and_clones(name);
            commit(&a, "f.txt", "one\nTWO from a\nthree\n");
            run(a.root(), &["push", "-q"]).unwrap();
            // Uncommitted in b, on the same line: the pull still runs.
            fs::write(b.root().join("f.txt"), "one\ntwo from b\nthree\n").unwrap();
            let pulled = b.pull_with(mode).unwrap();
            assert!(pulled.conflicts, "{name}: {}", pulled.output);
            assert_eq!(conflicted(&b), ["f.txt"], "{name}");
            assert_eq!(b.operation().unwrap(), None, "{name}");
            let file = b.conflict_file("f.txt").unwrap();
            let m = file.merged.unwrap();
            let Chunk::Clash(c) = &m.chunks[1] else { panic!("{name}: {m:?}") };
            assert_eq!((c.yours.as_str(), c.incoming.as_str()), ("two from b\n", "TWO from a\n"), "{name}");
            b.resolve_with("f.txt", &m.resolved(&[Some(Pick::YoursThenIncoming)]).unwrap()).unwrap();
            // Resolved: your change, unstaged as before, on top of what came in.
            let status = b.status().unwrap();
            assert_eq!(status.files.len(), 1, "{name}");
            assert!(!status.files[0].conflicted && !status.files[0].has_staged(), "{name}");
            let text = fs::read_to_string(b.root().join("f.txt")).unwrap();
            assert_eq!(text, "one\ntwo from b\nTWO from a\nthree\n", "{name}");
        }
    }

    #[test]
    fn a_merge_stops_on_its_conflicts_and_goes_on_once_they_are_resolved() {
        let (a, b) = remote_and_clones("merge");
        commit(&a, "f.txt", "one\nTWO from a\nthree\n");
        run(a.root(), &["push", "-q"]).unwrap();
        commit(&b, "f.txt", "one\ntwo from b\nthree\n");
        let pulled = b.pull_with(crate::PullMode::Merge).unwrap();
        assert!(pulled.conflicts);
        assert_eq!(b.operation().unwrap(), Some(Operation::Merge { incoming: Some("main".into()) }));
        // Merging, yours is the branch's own commit.
        let file = b.conflict_file("f.txt").unwrap();
        let Chunk::Clash(c) = &file.merged.unwrap().chunks[1] else { panic!() };
        assert_eq!(c.yours, "two from b\n");
        b.resolve_side("f.txt", Side::Incoming).unwrap();
        assert!(conflicted(&b).is_empty());
        let done = b.continue_operation().unwrap();
        assert!(!done.conflicts, "{}", done.output);
        assert_eq!(b.operation().unwrap(), None);
        assert_eq!(fs::read_to_string(b.root().join("f.txt")).unwrap(), "one\nTWO from a\nthree\n");
        let parents = run(b.root(), &["rev-list", "--parents", "-1", "HEAD"]).unwrap().stdout_str();
        assert_eq!(parents.split_whitespace().count(), 3, "a merge commit");
    }

    #[cfg(unix)]
    #[test]
    fn a_commit_hook_that_refuses_the_merge_is_an_error_not_a_conflict() {
        use std::os::unix::fs::PermissionsExt;
        let (a, b) = remote_and_clones("hook");
        commit(&a, "f.txt", "one\nTWO from a\nthree\n");
        run(a.root(), &["push", "-q"]).unwrap();
        commit(&b, "f.txt", "one\ntwo from b\nthree\n");
        assert!(b.pull_with(crate::PullMode::Merge).unwrap().conflicts);
        b.resolve_side("f.txt", Side::Yours).unwrap();
        let hook = b.root().join(".git/hooks/pre-commit");
        fs::write(&hook, "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        let e = b.continue_operation().unwrap_err().to_string();
        assert!(e.contains("lint failed"), "{e}");
        assert!(matches!(b.operation().unwrap(), Some(Operation::Merge { .. })));
        fs::remove_file(&hook).unwrap();
        assert!(!b.continue_operation().unwrap().conflicts);
    }

    #[test]
    fn a_rebase_stops_names_its_step_and_aborts_back() {
        let (a, b) = remote_and_clones("rebase");
        commit(&a, "f.txt", "one\nTWO from a\nthree\n");
        run(a.root(), &["push", "-q"]).unwrap();
        commit(&b, "f.txt", "one\ntwo from b\nthree\n");
        let before = run(b.root(), &["rev-parse", "HEAD"]).unwrap().stdout_str();
        let pulled = b.pull_with(crate::PullMode::Rebase).unwrap();
        assert!(pulled.conflicts);
        let Some(Operation::Rebase { branch, onto, step }) = b.operation().unwrap() else { panic!() };
        assert_eq!((branch.as_deref(), onto.as_deref(), step), (Some("main"), Some("origin/main"), Some((1, 1))));
        // Rebasing, yours is the commit replayed.
        let file = b.conflict_file("f.txt").unwrap();
        let Chunk::Clash(c) = &file.merged.unwrap().chunks[1] else { panic!() };
        assert_eq!(c.yours, "two from b\n");
        b.abort_operation().unwrap();
        assert_eq!(b.operation().unwrap(), None);
        assert_eq!(run(b.root(), &["rev-parse", "HEAD"]).unwrap().stdout_str(), before);
    }

    #[test]
    fn a_file_one_side_deleted_resolves_whole() {
        let (a, b) = remote_and_clones("deleted");
        run(a.root(), &["rm", "-q", "f.txt"]).unwrap();
        run(a.root(), &["commit", "-q", "-m", "gone"]).unwrap();
        run(a.root(), &["push", "-q"]).unwrap();
        commit(&b, "f.txt", "one\nchanged\nthree\n");
        assert!(b.pull_with(crate::PullMode::Merge).unwrap().conflicts);
        let file = b.conflict_file("f.txt").unwrap();
        assert!(file.in_yours && !file.in_incoming && !file.has_clashes());
        b.resolve_side("f.txt", Side::Incoming).unwrap();
        assert!(!b.root().join("f.txt").exists());
        assert!(!b.continue_operation().unwrap().conflicts);
    }

    #[test]
    fn local_changes_resolved_to_a_deletion_stay_unstaged() {
        let (a, b) = remote_and_clones("deleted-local");
        run(a.root(), &["rm", "-q", "f.txt"]).unwrap();
        run(a.root(), &["commit", "-q", "-m", "gone"]).unwrap();
        run(a.root(), &["push", "-q"]).unwrap();
        // Uncommitted in b: the pull deletes the file the stashed change is to.
        fs::write(b.root().join("f.txt"), "one\nchanged\nthree\n").unwrap();
        assert!(b.pull_with(crate::PullMode::Merge).unwrap().conflicts);
        assert_eq!(b.operation().unwrap(), None);
        b.resolve_side("f.txt", Side::Incoming).unwrap();
        assert!(!b.root().join("f.txt").exists());
        let status = b.status().unwrap();
        assert!(status.files.iter().all(|f| !f.conflicted && !f.has_staged()), "{:?}", status.files);
    }
}
