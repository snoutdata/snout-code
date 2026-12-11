//! What the Branches pane does to a branch beyond checking it out: merge, rebase,
//! fast-forward, push, reset, rename and tracking.

use serde::{Deserialize, Serialize};

use crate::Combined;
use crate::error::{Error, Result};
use crate::repo::Repo;

/// How far `git reset` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResetMode {
    /// Move the branch only; the changes since stay staged.
    Soft,
    /// Move the branch and the index; the changes since stay in the files, unstaged.
    Mixed,
    /// Move the branch and make the files match; uncommitted changes are lost.
    Hard,
}

impl ResetMode {
    fn flag(self) -> &'static str {
        match self {
            Self::Soft => "--soft",
            Self::Mixed => "--mixed",
            Self::Hard => "--hard",
        }
    }
}

impl Repo {
    /// Merge `rev` into the current branch. Where it clashes, the merge stops with the
    /// conflicts in the working tree to resolve: [`Combined::conflicts`].
    pub fn merge(&self, rev: &str) -> Result<Combined> {
        let rev = self.verified(rev)?;
        self.stopped_or_done(&["merge", "--no-edit", &rev])
    }

    /// Rebase the current branch onto `rev`, stopping where a commit clashes.
    pub fn rebase(&self, rev: &str) -> Result<Combined> {
        let rev = self.verified(rev)?;
        self.stopped_or_done(&["rebase", &rev])
    }

    /// Move local branch `name` forward to its upstream, only when no commit of its own is
    /// left behind. The checked-out branch moves its files along; any other moves just its ref.
    pub fn fast_forward(&self, name: &str) -> Result<String> {
        let up = self.git(&["for-each-ref", "--format=%(upstream)", &format!("refs/heads/{name}")])?;
        let up = up.stdout_str().trim().to_owned();
        if up.is_empty() {
            return Err(Error::Invalid(format!("`{name}` has no upstream")));
        }
        let head = self.status()?.branch.head;
        if head.as_deref() == Some(name) {
            Ok(self.git(&["merge", "--ff-only", &up])?.text())
        } else {
            Ok(self.git(&["fetch", ".", &format!("{up}:refs/heads/{name}")])?.text())
        }
    }

    /// Push local branch `name` to its upstream; one without an upstream goes to a branch of
    /// its own name on `origin` (else the first remote), which becomes its upstream. With
    /// `run_hooks` false the pre-push hook is skipped (`--no-verify`).
    pub fn push_branch(&self, name: &str, run_hooks: bool) -> Result<String> {
        let remote = self.config(&format!("branch.{name}.remote"));
        let merge = self.config(&format!("branch.{name}.merge"));
        if let (Some(remote), Some(merge)) = (remote, merge)
            && remote != "."
        {
            let spec = format!("refs/heads/{name}:{merge}");
            let verify: &[&str] = if run_hooks { &[] } else { &["--no-verify"] };
            return Ok(self.git(&[&["push"][..], verify, &[&remote, &spec]].concat())?.text());
        }
        let remotes = self.remotes()?;
        let remote = remotes
            .iter()
            .find(|(n, _)| n == "origin")
            .or(remotes.first())
            .map(|(n, _)| n.clone())
            .ok_or_else(|| Error::Invalid("no remote configured".into()))?;
        self.push_to(name, &remote, name, true, run_hooks)
    }

    /// Push local branch `name` to `branch` on `remote`; `track` makes that its upstream, and
    /// `run_hooks` false skips the pre-push hook (`--no-verify`).
    pub fn push_to(&self, name: &str, remote: &str, branch: &str, track: bool, run_hooks: bool) -> Result<String> {
        let branch = branch.trim();
        self.git(&["check-ref-format", "--branch", branch])
            .map_err(|_| Error::Invalid(format!("`{branch}` is not a valid branch name")))?;
        if !self.remotes()?.iter().any(|(n, _)| n == remote) {
            return Err(Error::Invalid(format!("no remote named `{remote}`")));
        }
        let spec = format!("refs/heads/{name}:refs/heads/{branch}");
        let mut args = vec!["push"];
        if !run_hooks {
            args.push("--no-verify");
        }
        if track {
            args.push("-u");
        }
        args.extend([remote, spec.as_str()]);
        Ok(self.git(&args)?.text())
    }

    /// Move the current branch to `rev`, as far as `mode` says.
    pub fn reset(&self, rev: &str, mode: ResetMode) -> Result<()> {
        let rev = self.verified(rev)?;
        self.git(&["reset", mode.flag(), &rev])?;
        Ok(())
    }

    /// Rename local branch `old` to `new`.
    pub fn rename_branch(&self, old: &str, new: &str) -> Result<()> {
        let new = new.trim();
        self.git(&["check-ref-format", "--branch", new])
            .map_err(|_| Error::Invalid(format!("`{new}` is not a valid branch name")))?;
        self.git(&["branch", "-m", "--", old, new])?;
        Ok(())
    }

    /// Make remote branch `upstream` (e.g. `origin/main`) the one local branch `name` tracks.
    pub fn set_upstream(&self, name: &str, upstream: &str) -> Result<()> {
        let upstream = self.verified(&format!("refs/remotes/{upstream}"))?;
        self.git(&["branch", &format!("--set-upstream-to={upstream}"), "--", name])?;
        Ok(())
    }

    /// Local branch `name` tracks nothing any more.
    pub fn unset_upstream(&self, name: &str) -> Result<()> {
        self.git(&["branch", "--unset-upstream", "--", name])?;
        Ok(())
    }

    /// `rev`, once Git knows it as a commit (so it cannot pass for an option).
    fn verified(&self, rev: &str) -> Result<String> {
        let rev = rev.trim();
        if rev.starts_with('-')
            || !self.git_raw(&["rev-parse", "-q", "--verify", &format!("{rev}^{{commit}}")])?.success
        {
            return Err(Error::Invalid(format!("`{rev}` is not a commit")));
        }
        Ok(rev.to_owned())
    }

    fn config(&self, key: &str) -> Option<String> {
        let out = self.git_raw(&["config", "--get", key]).ok()?;
        let v = out.stdout_str().trim().to_owned();
        (out.success && !v.is_empty()).then_some(v)
    }
}

/// Whether a failed push was stopped by the repository's own pre-push hook rather than by
/// the remote: git gave up on the refs without reaching the remote to report on any of them.
pub fn push_stopped_by_hook(message: &str) -> bool {
    message.contains("failed to push some refs")
        && !message.lines().any(|l| {
            let l = l.trim_start();
            l.starts_with("To ") || l.starts_with("! [") || l.starts_with("fatal:") || l.contains("refspec")
        })
}

/// The program a failed hook could not find, from what its shell said: `node: command not
/// found` (bash), `command not found: node` (zsh), `sh: 1: node: not found` (dash),
/// `env: node: No such file or directory` (a `#!/usr/bin/env node` script), or a hook's own
/// `no node on PATH`. None when nothing says a program was missing.
pub fn missing_program(message: &str) -> Option<String> {
    let name = |s: &str| -> Option<String> {
        let s = s.trim().trim_matches(['\'', '"', '`']);
        let s = s.rsplit('/').next().unwrap_or(s);
        let ok = !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
        ok.then(|| s.to_owned())
    };
    message.lines().map(str::trim).find_map(|l| {
        if let Some((_, after)) = l.split_once("command not found: ") {
            return name(after);
        }
        if let Some(before) = l.strip_suffix(": command not found").or_else(|| l.strip_suffix(": not found")) {
            return name(before.rsplit(": ").next().unwrap_or(before));
        }
        if let Some((_, rest)) = l.split_once("env: ")
            && let Some(before) = rest.strip_suffix(": No such file or directory")
        {
            return name(before);
        }
        let lower = l.to_ascii_lowercase();
        let at = lower.find("no ")?;
        let rest = &l[at + 3..];
        let (prog, tail) = rest.split_once(' ')?;
        (tail.starts_with("on PATH") || tail.starts_with("in PATH") || tail.starts_with("found on PATH"))
            .then(|| name(prog))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_run as run;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("snout-branch-ops-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn configure(dir: &Path) {
        for args in [
            ["config", "user.name", "T"],
            ["config", "user.email", "t@example.com"],
            ["config", "commit.gpgsign", "false"],
        ] {
            run(dir, &args).unwrap();
        }
    }

    fn commit(repo: &Repo, file: &str, text: &str) {
        fs::write(repo.root().join(file), text).unwrap();
        repo.stage(&[file.into()]).unwrap();
        repo.commit(&format!("edit {file}"), false, &[]).unwrap();
    }

    fn head(repo: &Repo) -> String {
        repo.git(&["rev-parse", "HEAD"]).unwrap().stdout_str().trim().to_owned()
    }

    fn branch(repo: &Repo, name: &str) -> crate::Branch {
        repo.branches().unwrap().into_iter().find(|b| b.name == name).unwrap()
    }

    /// A bare remote, and a clone of it on `main` with one commit pushed.
    fn cloned(name: &str) -> (PathBuf, Repo) {
        let dir = scratch(name);
        let remote = dir.join("remote.git");
        run(&dir, &["init", "-q", "--bare", "-b", "main", &remote.to_string_lossy()]).unwrap();
        let work = dir.join("work");
        run(&dir, &["clone", "-q", &remote.to_string_lossy(), &work.to_string_lossy()]).unwrap();
        configure(&work);
        run(&work, &["checkout", "-q", "-b", "main"]).unwrap();
        let repo = Repo::open(&snout_host::local(), &work).unwrap();
        commit(&repo, "a.txt", "a\n");
        repo.push(true).unwrap();
        (dir, repo)
    }

    #[test]
    fn merge_and_rebase_stop_on_conflicts_until_aborted() {
        let dir = scratch("merge");
        let repo = Repo::init(&snout_host::local(), &dir).unwrap();
        configure(&dir);
        run(&dir, &["checkout", "-q", "-b", "main"]).unwrap();
        commit(&repo, "f.txt", "base\n");
        repo.create_branch("side", None, true).unwrap();
        commit(&repo, "s.txt", "side\n");
        run(&dir, &["checkout", "-q", "main"]).unwrap();
        commit(&repo, "m.txt", "main\n");

        // Rebase main onto side: side's file arrives, main's commit is replayed.
        repo.rebase("side").unwrap();
        assert!(dir.join("s.txt").exists() && dir.join("m.txt").exists());
        // Merging side again changes nothing; a clash stops, for it to be resolved or aborted.
        repo.merge("side").unwrap();
        repo.create_branch("clash", Some("side"), true).unwrap();
        commit(&repo, "f.txt", "clash\n");
        run(&dir, &["checkout", "-q", "main"]).unwrap();
        commit(&repo, "f.txt", "main\n");
        let before = head(&repo);
        assert!(repo.merge("clash").unwrap().conflicts);
        assert!(matches!(repo.operation().unwrap(), Some(crate::Operation::Merge { .. })));
        repo.abort_operation().unwrap();
        assert_eq!(head(&repo), before);
        assert_eq!(fs::read_to_string(dir.join("f.txt")).unwrap(), "main\n");
        assert!(repo.rebase("clash").unwrap().conflicts);
        assert!(matches!(repo.operation().unwrap(), Some(crate::Operation::Rebase { .. })));
        repo.abort_operation().unwrap();
        assert_eq!(head(&repo), before);
        assert!(repo.merge("--help").is_err() && repo.merge("no-such").is_err());

        // Reset main back to side: soft keeps the changes staged.
        repo.reset("side", ResetMode::Soft).unwrap();
        assert!(repo.status().unwrap().staged_count() > 0);
        repo.reset("HEAD", ResetMode::Hard).unwrap();
        assert!(repo.status().unwrap().files.is_empty());

        repo.rename_branch("clash", "clash-2").unwrap();
        assert!(repo.rename_branch("clash-2", "bad name").is_err());
        assert!(repo.branches().unwrap().iter().any(|b| b.name == "clash-2"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn push_track_and_fast_forward() {
        let (dir, repo) = cloned("push");
        // A branch of its own pushes to its own name and tracks it.
        repo.create_branch("feature", None, false).unwrap();
        repo.push_branch("feature", true).unwrap();
        assert_eq!(branch(&repo, "feature").upstream.as_deref(), Some("origin/feature"));
        // Push To another name, tracking it.
        repo.push_to("feature", "origin", "other", true, true).unwrap();
        assert_eq!(branch(&repo, "feature").upstream.as_deref(), Some("origin/other"));
        assert!(repo.push_to("feature", "nowhere", "x", false, true).is_err());
        repo.unset_upstream("feature").unwrap();
        assert_eq!(branch(&repo, "feature").upstream, None);
        repo.set_upstream("feature", "origin/main").unwrap();
        assert_eq!(branch(&repo, "feature").upstream.as_deref(), Some("origin/main"));
        assert!(repo.set_upstream("feature", "origin/none").is_err());

        // main moves on; feature (not checked out) and then main itself fast-forward.
        commit(&repo, "b.txt", "b\n");
        repo.push_branch("main", true).unwrap();
        repo.fast_forward("feature").unwrap();
        assert_eq!(branch(&repo, "feature").target, branch(&repo, "main").target);
        repo.reset("HEAD~1", ResetMode::Hard).unwrap();
        repo.fast_forward("main").unwrap();
        assert!(repo.root().join("b.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_pre_push_hook_stops_the_push_until_skipped() {
        let (dir, repo) = cloned("pre-push");
        let hook = repo.root().join(".git/hooks/pre-push");
        fs::write(&hook, "#!/bin/sh\necho 'pre-push: not today' >&2\nexit 1\n").unwrap();
        if cfg!(unix) {
            std::process::Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
        }
        commit(&repo, "b.txt", "b\n");
        let e = repo.push(true).unwrap_err().to_string();
        assert!(e.contains("pre-push: not today") && push_stopped_by_hook(&e), "{e}");
        repo.create_branch("feature", None, false).unwrap();
        assert!(push_stopped_by_hook(&repo.push_branch("feature", true).unwrap_err().to_string()));
        assert!(push_stopped_by_hook(&repo.push_to("main", "origin", "x", false, true).unwrap_err().to_string()));
        // Skipping the hook is the user's call; then it goes.
        repo.push(false).unwrap();
        repo.push_branch("feature", false).unwrap();
        repo.push_to("main", "origin", "x", false, false).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_the_remote_turns_back_is_not_a_hook() {
        for m in [
            "To github.com:a/b.git\n ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs to 'github.com:a/b.git'",
            "To github.com:a/b.git\n ! [remote rejected] main -> main (pre-receive hook declined)\nerror: failed to push some refs to 'github.com:a/b.git'",
            "error: src refspec main does not match any\nerror: failed to push some refs to 'origin'",
            "fatal: Authentication failed for 'https://github.com/a/b.git/'",
        ] {
            assert!(!push_stopped_by_hook(m), "{m}");
        }
        assert!(push_stopped_by_hook("error: failed to push some refs to 'github.com:a/b.git'"));
    }

    #[test]
    fn the_program_a_hook_could_not_find_is_named() {
        for (said, program) in [
            (".husky/pre-push: line 4: node: command not found", "node"),
            ("zsh:1: command not found: pnpm", "pnpm"),
            ("sh: 1: npx: not found", "npx"),
            ("env: node: No such file or directory", "node"),
            ("env: 'node': No such file or directory", "node"),
            ("pre-push: no node on PATH, so nothing was checked. Fix the toolchain", "node"),
            ("hook: /usr/local/bin/yarn: not found", "yarn"),
        ] {
            let e = format!("`git push` failed: {said}\nerror: failed to push some refs to 'x'");
            assert_eq!(missing_program(&e).as_deref(), Some(program), "{said}");
        }
        for said in [
            "error: failed to push some refs to 'x'",
            "lint: 3 problems found",
            "error: no tests found on this branch",
            "fatal: not found: the remote said no",
        ] {
            assert_eq!(missing_program(said), None, "{said}");
        }
    }
}
