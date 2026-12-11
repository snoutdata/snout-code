//! Git operations for snout.
//!
//! Everything here shells out to the `git` CLI so that the user's own configuration
//! (credential helpers, SSH agent, hooks, `pull.rebase`, ...) applies unchanged.
//!
//! The API is deliberately front-end agnostic: all results are plain `serde`-serializable
//! values, so the same calls can back the desktop GUI and an MCP server.

pub mod art;
mod auth;
pub mod blame;
mod branch_ops;
mod branches;
mod checkout;
pub mod claude;
mod conflict;
pub mod credentials;
mod diff;
pub mod diff_layout;
mod discover;
mod error;
mod git;
mod github;
mod gitignore;
pub mod graph;
pub mod groups;
pub mod gutter;
mod log;
pub mod pty;
mod pull;
mod repo;
mod scope;
mod status;
pub mod survey;
mod tags;
pub mod term;

pub use scope::{Scope, branch_name_problem, on_disk, repo_dir_name, stage_paths, unstage_paths};

pub use auth::{SignInKind, SignInProblem};
pub use branch_ops::{ResetMode, missing_program, push_stopped_by_hook};
pub use branches::{Branch, BranchKind};
pub use checkout::{CheckoutOutcome, CheckoutTarget, LocalChanges};
pub use conflict::{Chunk, Clash, Combined, ConflictFile, Merged, Operation, Pick, Side, yours_is_theirs};
pub use diff::{DiffBase, DiffRow, FileDiff, RowKind};
pub use discover::find_repos;
pub use error::{Error, Result};
pub use github::github_web_url;
pub use gitignore::{IgnoreRule, ignore_rules};
pub use log::{Commit, CommitDetails, CommitFile};
pub use pull::{PullMode, PullProblem};
pub use repo::{NoRepo, Repo, Tracking, can_trash};
pub use snout_host::{Host, HostRef};
pub use status::{BranchInfo, Change, FileEntry, Status};
pub use tags::Tag;
