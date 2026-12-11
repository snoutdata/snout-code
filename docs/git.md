# Git

The Git view is where you see what changed, read the diff, commit, switch branches and sync with the remote.

Show it with **View ▸ Git**, ⌘2, or the Git icon in the activity bar. ⌘1 goes back to the Project view. The Git commands are also in the **Repository** menu and in the command palette (⇧⌘P).

The project you open is a Git repository, or a folder inside one. The Git view shows that repository until you pick another one in the Repositories list. See [Projects](projects.md) for opening and closing projects.

## The layout

![The Git view](images/git-view.png)

*The shop's changes, the diff of one file, the branches, and the history with its graph.*

- **Toolbar** across the top: Open, Pull, Fetch, Push, Stage, Unstage, Discard, Delete, Refresh, Check Out…, New Branch, then the theme menu, GitHub and your agent's button, named after the agent in the console (**Claude**, **Codex**, and so on).
- **Left column:** the Repositories list, and below it the branches and tags.
- **Middle:** Files and Commit side by side, Changes under them, and the Journal at the bottom.
- **Right:** your agent's console, when it is open (⌘J). See [Coding agents](agents.md).

Drag the edges between panes to resize them. In a small window the panes keep their places and give way to fit: the console narrows first, table columns tighten, and toolbar buttons shrink to icons with their names in the tooltip. In the smallest windows, the left column steps aside while the console is open. Your sizes come back when the window grows. In the Git view, the status bar shows the branch, its upstream and how far ahead (↑) and behind (↓) it is, for example `main → origin/main  ↑1`.

SnoutCode reads the repository again when the window comes forward, when you press F5 (**View ▸ Refresh**), and while the console's agent is working.

## Repositories

The Repositories list holds the repositories you have opened, and lets you file them in groups.

- **Show** a repository: double-click it (one click only picks it out). The Git view shows it, and everything in the Git view acts on it. The project stays as it is: the title bar's branch menu, the status bar's branch and the project's trees keep showing, and acting on, the project's own repository. Double-click the project's repository to show it in the Git view again, as you left it.
- **See its state:** the open repository shows its branch with ↑ and ↓ counts and its number of changed files. Others show what there is to pull, once the background fetch has counted it. A repository that is no longer on disk is marked **missing**.
- **Narrow the files to a folder:** the open repository expands into its folders, each with its number of changed files. Click a folder to show only the changes under it; click the repository, or the `in folder/ ✕` chip in Files, to show them all again.
- **Filter** the list: the field appears once you have more than 6 repositories. It matches repository and group names.
- **Right-click** a repository for **Open as Project** (any repository but the project's own: it becomes the project), **Move to group** (a group, **No group**, or **New group…**), **Reveal in Finder**, **Open in External Terminal**, **Copy path** and **Remove from list**. Removing the project's repository closes the project; removing another one that is shown takes the Git view back to the project's.

### Groups

- **Create a group:** click **+** above the list and choose **New group…**, or right-click a group. The dialog asks for its name.
- **File a repository:** drag it onto a group, or use **Move to group** in its context menu.
- **Take it out of its group:** drag it onto the empty space below the list.
- **Rename** or **delete** a group from its context menu. Deleting a group keeps its repositories in the list.

A closed group still shows when one of its repositories has commits to pull.

### Adding repositories

The **+** button above the list has:

- **Add local repository…**: pick a repository's folder. It joins the list and the Git view shows it; the project stays as it is. To make it the project, use **Open as Project** in its context menu, or **File ▸ Open Project…** (⌘O). When a folder opened as the project is not in a Git repository, SnoutCode asks what to do: **Find repositories inside** looks through its subfolders and adds every repository it finds, and **Initialize a repository here** runs `git init`.
- **Find repositories in folder…** (also **File ▸ Find Repositories in Folder…**): adds every repository up to 4 levels below the folder you pick.
- **Clone from GitHub…** (also **File ▸ Clone from GitHub…**): enter the URL and the folder to clone into. The dialog shows where the clone lands, then clones it, adds it to the list and shows it in the Git view; the project stays as it is (with no project open, the clone opens as the project). Any Git URL works.
- **New group…**

You can also drag a folder from Finder onto the window to open it.

## Branches and tags

Below the Repositories list:

- **Local Branches**, then one section per remote, then **Tags** (with their count). Click a section's title to fold it.
- The current branch is in bold with a **HEAD** badge. A local branch that tracks a remote branch shows it after its name, beside a cloud: just the remote (`origin`) when the names match, else the whole name (`origin/main`). Branches show how far ahead (↑) and behind (↓) of their upstream they are, When the upstream was deleted on the remote (for example after its pull request was merged), the cloud becomes a crossed-out cloud with the remote struck through, and the tooltip says the branch is local only now. When HEAD is detached, a `HEAD (detached at …)` line says so.
- Hover a branch or tag to see its upstream and its last commit.
- **Double-click** a branch to check it out, or a tag to check it out detached. A remote branch checks out as a local branch of the same name.
- **Right-click** a branch for its menu (see below). A tag has **Check out (detached)**, **Create branch from tag…** and **Copy name**.
- **Delete a branch** with the trash can that appears when you hover its row.

The buttons at the top of this pane check out (⇧⌘O), create a branch and fetch.

### The branch menu

Right-click a branch in the pane. Where an item names the current branch, it acts on that branch.

- **Check out** (a remote branch: **Check out as** a local branch) and **Create branch from here…**
- **Merge into** the current branch, and **Rebase** the current branch **onto this**. Both run straight away. When they stop on conflicts, the conflicted files wait for you to resolve them; see [Conflicts](#conflicts).
- **Fast-forward to upstream** (local branches): moves the branch to its upstream when it is only behind, with no commits of its own. It works on any local branch, checked out or not, so you can bring a branch up to date without switching to it.
- **Push** (local branches): pushes this branch, checked out or not, to its upstream. A branch with no upstream goes to a branch of its own name on `origin` and tracks it from then on.
- **Push to…** (local branches): pick the remote and the branch name there, whether the branch should track it, and whether to **Run Git hooks** (see [When a hook stops a push](#when-a-hook-stops-a-push)).
- **Reset** the current branch **to here…**: **Soft** moves the branch only and keeps the changes since staged; **Mixed** also unstages them, keeping them in your files; **Hard** makes your files match too, and discards uncommitted changes (the dialog warns you when you have some).
- **Rename…** (local branches) and **Delete…** (a remote branch: **Delete from** the remote).
- **Set tracked branch…** (local branches): pick the remote branch it pulls from and pushes to. **Stop tracking** removes that link; the remote branch stays.
- **Show last commit** opens the branch's tip commit, and **Copy name** copies the branch's name.

### Deleting a branch

- **A local branch:** the dialog offers **Delete even if it is not fully merged**, and **Also delete** its upstream **on the remote** when it still exists there.
- **A remote branch:** the dialog asks before deleting it from the remote. Removing a branch from a remote affects everyone who uses it.

## Files

Files lists the changed files of the working tree: name (with the file type's icon), state and relative directory. The state is a small pill in its own colour: **Modified**, **Added**, **Deleted**, **Renamed**, **Untracked** or **Conflicted**, with **Staged** or **Partly staged** beside it once you stage the file. A long directory is shortened in its middle; point at it to read it whole. The header says how many files are changed and how many staged.

- **Sort** by a column: click its header; click again to reverse. An arrow marks the column and the order.
- **Resize** a column: point at the header and drag the handle that shows between two titles.
- **Filter** by name with the field in the header.
- **Double-click** a file to see its changes in a window of its own, both versions whole. See [A file's changes, whole](#a-files-changes-whole). A conflicted file opens in the conflict solver instead; see [Conflicts](#conflicts).
- **Select** a file to see its diff in Changes. The selection shows in the accent colour while the table has the keyboard, and in grey once you click elsewhere. ⌘-click adds or removes a file, ⇧-click selects a range, and ⌘A selects every file shown (when no text field has the keyboard).
- **Right-click** for **Resolve Conflict…** and **Resolve with AI** (on a conflicted file), **Stage**, **Unstage**, **Discard…**, **Delete…**, **Add to .gitignore**, **Open in Editor**, **Show History**, **Reveal in Finder**, **Open in External Terminal** and **Copy path**. A right-click on a file that is not selected selects it first.
- **Open in Editor** opens the file in a tab of the editor, in this window, without making its repository the project. The item is greyed out for a deleted file.
- **Add to .gitignore** ignores the selected untracked files: by name (**src/notes.sql**, or **These 3 files**), by their folder (**db/**) when they share one, or by their extension (**All .sql files**) when they share one. The rule goes at the end of the repository's `.gitignore`, which SnoutCode makes when there is none, and the files leave the list. A tracked file stays tracked whatever `.gitignore` says, so the item is greyed out for tracked files.

When nothing has changed, Files says the working tree is clean.

![A project with nothing to commit](images/git-clean.png)

### Staging, discarding and deleting

Stage, Unstage, Discard and Delete act on the selected files. They are on the toolbar, in the context menu and in the **Repository** menu (**Stage**, **Unstage**, **Discard Changes…**, **Move to Trash…**).

- **Discard** puts the files back as they are in HEAD. Untracked files are deleted. SnoutCode asks first, because this cannot be undone: the dialog lists each file with its state, and goes ahead only when you click **Discard** or press ⌘⌫. ⏎ does not discard; Esc cancels.
- **Delete** (⌘⌫) moves the files to the Trash, where you can still get them back. SnoutCode asks first; click **Move to Trash** or press ⌘⌫ again.

![Discard asks first, listing the files](images/git-discard.png)

## Changes

Changes shows the diff of the selected file.

- **Compare:** the menu in the header picks what to compare: **HEAD ↔ Working tree**, **Index ↔ Working tree** or **HEAD ↔ Index**.
- **Layout:** **Unified** or **Side by Side**.
- **Compact** hides unchanged lines away from the changes, keeping 3 lines of context around each.
- **Select and copy:** drag across the text to select it, double-click a word, triple-click a line, ⇧-click to extend. Side by side, a selection stays in the side it began in. ⌘C, or **Copy** in the context menu, copies it, with tabs as they are in the file. The lines the side does not have, and the unchanged lines left out, are not copied.

The same choices are in **View ▸ Side by Side Diff**, **Unified Diff** and **Compact Diff**. A binary file, or one too large to show, says so instead.

### A file's changes, whole

Double-click a file in Files to see its changes in a window of its own, the whole of both versions side by side, with nothing left out. It opens at the first change. Move it, maximize it or make it full screen as any window, on another display if you have one. Double-click another file and it shows in the same window.

- **↑ and ↓** in the bar, or F7 and ⇧F7, go to the next and previous change. The bar says which change you are on, such as **2 of 5**.
- **Compare** picks what to compare, as in Changes; the window starts with what Changes compares.
- **Unified** or **Side by Side**, as in Changes.
- **Compact** hides unchanged lines away from the changes, in this window only.
- **Stage** stages the file (with **HEAD ↔ Index**, **Unstage** unstages it). The window shows the file as it is afterwards.
- **Open in Editor** opens the file at the change you are on, in the main window. This window stays open.
- Select and copy as in Changes.
- The window keeps its size for next time.
- Esc, or the window's close button, closes it.

![A file's changes, both versions whole](images/git-diff-window.png)

## Commit

1. Type the message in the Commit box.
2. Press ⌘↩, or click **Commit**.

You do not have to stage first. The label beside the Commit button says what the commit takes:

- the staged changes, when anything is staged;
- otherwise the files selected in Files;
- otherwise every changed file.

With the [Commit tab](#the-commit-tab) in front, it takes the files checked there instead.

**Amend last commit** replaces the last commit with this one. With nothing new to add, only its message changes.

### Draft the message with your agent

Click **Draft** (or **Git ▸ Draft Commit Message**) to have the agent in the console write the message: Claude Code, Codex, opencode, Amp or a command of your own. It reads exactly what the commit would record, follows the style of your recent commit subjects, and builds on anything you already typed. The message lands in the box for you to read and change. Click **Stop** to cancel.

You do not need the console open first. If it is closed, it opens as the agent's toolbar button opens it, and if the agent is not running, it starts. An agent busy on something else finishes that first, and one asking you a question gets your answer first. If the agent is not installed, the console offers to install it; click **Draft** again once it has. See [Coding agents](agents.md).

Picking another agent or starting a new session while a Draft is writing ends that Draft, and the Commit pane says so. Click **Draft** again to ask the new agent.

Draft needs no extra permission from the agent. An agent whose sandbox cuts it off from SnoutCode, such as Codex, reads the change and leaves the message in SnoutCode's private folder for this window, so it does not stop to ask for approval.

## The Commit tab

The Repositories box has a second tab, **Commit**, for picking the files to commit by checking them. Click **Commit** at the top of the box to switch to it, and **Repositories** to switch back; the tab shows how many files changed. It takes the box's room only while it is in front.

![The Commit tab, with the Commit pane taking the checked files](images/commit-tab.png)

The tab lists the shown repository's changed files in a tree:

- **Changes**: the files Git tracks that changed, by folder. They start checked.
- **Unversioned Files**: the files Git does not know yet. They start unchecked.

Check the files the commit takes. A folder's or a group's box checks or unchecks everything in it, and shows a dash when only some of it is checked. Click a group or a folder to fold it. A long folder path shows its last names, and the whole path when you point at it.

Click a file to see its diff in Changes, as a click in Files does; the click does not change what is checked. Double-click a file to open it in the editor. Right-click it for **Open in Editor**, **Show History**, **Reveal in Finder** and **Copy path**.

While the tab is in front, the [Commit pane](#commit) commits the checked files: the line beside its button says how many, and **Draft** writes the message from them. The commit takes the checked files as they are on disk, and nothing else: what you staged of other files stays staged for later. Unversioned files you checked are added. Switch back to Repositories and the Commit pane commits what is staged, or the files selected in Files, as before.

## Check Out

Press ⇧⌘O (outside an editor), click **Check Out…** on the toolbar, or use **Git ▸ Check Out…**.

1. Type to filter. The list has **Local branches**, **Remote branches** (those without a local branch of the same name) and **Tags**. Type a SHA or an expression such as `HEAD~2` to get that **Commit**.
2. Pick one with a click, then **Check Out**, or double-click it, or press Return.

With uncommitted changes, choose what happens to them:

- **Keep them:** carry the changes across as they are. Git refuses if they would be overwritten.
- **Stash and re-apply:** put them aside, switch, then bring them back. If bringing them back conflicts, SnoutCode says so and the stash is kept, so nothing is lost.

Checking out a tag or a commit leaves HEAD detached; the dialog warns you. Create a branch if you want to keep new commits.

A branch you double-click in the branches pane asks the same question when you have uncommitted changes.

### The branch menu in the title bar

Click the branch name in the title bar for a quick menu: **New Branch…**, **Fetch**, **Pull** and **Push**, then your **Local** and **Remote** branches with a search field. Click a branch to check it out.

## New branch

Click **New Branch** on the toolbar, use **Git ▸ New Branch…**, or choose **Create branch from here…** on a branch, tag or commit.

Enter the name. The dialog shows where the branch starts (HEAD, unless you started from a branch, tag or commit) and has **Check out the new branch**. A name Git would not accept cannot be created.

## Journal

The Journal, at the bottom, lists recent commits on a graph of their branches and merges, with the message, author, date and short SHA. Branch and tag badges sit beside the message, and commits not yet pushed are drawn solid. Drag the handles between the column titles to resize the columns.

- **Search** by message, author, SHA or ref in the field at the top right. While a search is on, the graph is hidden.
- **Click** a commit to open it in the commit view.
- **Right-click** a commit for **Show changes**, **Check out this commit (detached)**, **Create branch here…**, **Copy SHA** and **Copy message**.

### The history of a file

**Show History** narrows the Journal to the commits that changed one file, newest first, following it through renames. It is on the right-click menu of a file in the Project view, in the Git view's changed files and in a commit's files, and **Git ▸ Show History of File** (or the command palette) does it for the file in front.

**History of** and the file's name show at the top of the Journal while it is on; click it to see the whole Journal again. Click a commit to open it with that file's diff picked, by the name the file had in that commit. ↑ and ↓ in the commit view step through the file's commits. Search narrows them as usual.

The **Output** tab beside Journal shows what Git printed for the last commands, errors in red. **Clear** empties it.

## Commit view

Click a commit in the Journal to see what it did:

- **Files:** the files it changed. Select one to see its diff against the parent.
- **Commit:** its badges, full message, author and date, the committer when it differs, the full SHA (with **Copy**) and its parents. Click a parent to go to it.
- **Changes:** the diff of the selected file, with the same Unified, Side by Side and Compact choices.

Press ↑ or ↓ to move to the previous or next commit. Press Esc, or click **Working tree**, to go back.

![A merge commit in the Commit view](images/git-commit.png)

*A merge, and the diff of a file it brought in.*

## Pull, fetch and push

The buttons are on the toolbar, in the **Repository** menu and in the title bar's branch menu.

- **Pull** runs `git pull --prune --autostash` with your repository's settings, so branches deleted on the remote go away and the local branches that tracked them show it. You can pull with uncommitted changes: Git puts them aside for the pull and brings them back after it. Where they, or your commits, clash with what came in, the pull stops with the conflicts for you to resolve; see [Conflicts](#conflicts).
- **Fetch** runs `git fetch --all --prune`.
- **Push** runs `git push`, and sets the upstream on the first push. The button shows how many commits there are to push.

They use your normal Git credentials, as in a terminal.

### When a pull cannot combine the branches

- **Both sides have new commits** and your settings do not say how to combine them: choose **Merge** (join both histories with a merge commit; nothing is rewritten) or **Rebase** (replay your commits on top of the remote ones, for a straight history).
- **No shared history** (the remote was recreated or its history rewritten): **Reset to** the upstream makes your branch match it exactly. Your current commits stay on a backup branch, which SnoutCode names afterwards, so nothing is lost. Commit or stash your uncommitted changes first; until then the reset is not offered.

Each dialog shows what Git reported. When Git stops with an error (a push the remote turns back, for example), **Something went wrong** shows Git's own words, with **Copy** to put them on the clipboard.

![A push the remote turned back](images/git-error.png)

## Conflicts

A pull, a merge or a rebase stops when both sides changed the same lines. The files that clash are **Conflicted** in Files, and a bar over Files says what Git is in the middle of, such as **Merging origin/main into main** or **Rebasing main onto origin/main, commit 2 of 3**, and how many files are left.

![A merge stopped on conflicts](images/git-conflicts.png)

The bar has:

- **Resolve…** opens the conflict solver on the first conflicted file.
- **Resolve with AI** asks your agent in the console to resolve every conflicted file: it reads both sides and the commits behind them, keeps what both meant, removes the markers and marks each file resolved. It does not commit, continue or abort; that stays with you.
- **Commit Merge** (in a merge) or **Continue** (in a rebase, cherry-pick or revert) finishes once no file is conflicted. A rebase that stops again at a later commit shows the bar again.
- **Skip Commit** (in a rebase or cherry-pick) leaves out the commit it stopped at.
- **Abort** undoes it all: the branch and files go back to how they were before.

When your uncommitted changes are what clashed (they were put aside for a pull or a checkout and brought back after it), nothing is in the middle: resolve the files and you are done. Your changes stay unstaged, as they were, and a copy of them stays in Git's stash.

### The conflict solver

The solver is a window of its own. The conflicted files are on its left; click one to show it. Each file shows in three columns: **Yours** on the left, **Result** in the middle and **Incoming** on the right, each named after what it is (your branch, the branch merged in, the commit being replayed). Yours is always your own work: in a rebase that is the commit being replayed, and for brought-back changes it is your uncommitted changes.

![The conflict solver](images/git-conflict-solver.png)

Each place where the two sides clash has a bar with what to take:

- **Take Yours** or **Take Incoming** puts that side in the result.
- **Both, Yours First** or **Both, Incoming First** puts both, one after the other.
- **Undo** takes the choice back.

Each time you choose, the solver goes on to the next clash still to choose. **All Yours** and **All Incoming** choose for every clash in the file at once. ↑ and ↓ in the bar, or F7 and ⇧F7, go from clash to clash, and the bar says how many are left. Once each clash is chosen, **Save and Mark Resolved** writes the result to the file and tells Git it is resolved, and the solver shows the next conflicted file. When none is left, it offers **Commit Merge** or **Continue**.

To write the result yourself, **Open in Editor** opens the file in the main window, conflict markers and all. Once you have removed the markers and saved, the solver offers **Mark Resolved**. A file that cannot be combined line by line, because it is binary or one side deleted it, shows what each side has: keep one side whole, or delete the file when that side deleted it. **Resolve with AI** is in the solver's bar too.

The window keeps its size for next time. Esc, or the window's close button, closes it.

### When a hook stops a push

Git runs your repository's `pre-push` hook before every push from SnoutCode, as it does in a terminal. When the hook refuses, nothing is sent, and **A pre-push hook stopped the push** shows everything the hook printed, then Git's own words, with **Copy**.

Fix what the hook found and click **Push Again**. To push past it this once, untick **Run Git hooks** first: the dialog warns that whatever the hook checks goes unchecked, and the push runs `git push --no-verify`. The box is ticked every time the dialog opens, so skipping a hook is always your own choice for that one push. **Push to…** has the same box.

**Fix with AI** hands the agent in the console what the hook and Git said. It finds the hook, reads what it runs and works out why it failed: it fixes real problems in your code (failing tests, lint, type errors) and sorts out a hook that could not run, but it never disables or skips the hook, and it leaves the push to you.

When the hook could not run because a program it needs was not found (`node: command not found`, for example), the dialog says so and names the program. The usual cause: SnoutCode starts Git with the PATH it was opened with, and tools such as nvm and Homebrew add their folders only in your terminal's shell, so a hook that works in a terminal can miss its program here. In that case **Fix with AI** is the main button, since pushing again would fail the same way.

### When Git cannot sign in

When a pull, fetch, push or clone fails because Git could not sign in to the remote, **Git could not sign in** names the server, says what went wrong and what to do about it, and shows Git's own words. It recognizes:

- **A credential helper that cannot run.** A repository copied from another computer brings its `.git/config` along, and with it a helper that may call a program not installed here (`gh`, say). The same happens when the credentials saved on this computer are lost. Install the program, or remove the helper and sign in again with your own credentials.
- **Credentials the server refuses**: a token that expired, was revoked, or belongs to another account.
- **No credentials at all**: no helper gave Git a user name, and SnoutCode never lets Git stop to ask in a hidden terminal.
- **A repository the server says is not there**, which is also what it tells an account that may not see it. With several accounts, the saved one may be the wrong one.
- **An SSH key the server does not accept**, or **a host key SSH does not know** yet or that changed.

When the helper calls a program by its name alone and Git cannot find it, but it is installed elsewhere (a window opened from the Finder runs Git without `/opt/homebrew/bin` on its `PATH`, where Homebrew puts `gh`), the dialog says so and **Fix Helper** comes first: it makes the helper call the program by its full path, in the file that set the helper (`.git/config`, or `~/.gitconfig`), and changes nothing else. ⏎ fixes it; then try again. The same repair is in [Credentials](#credentials).

**Fix with AI** sends the console's agent (Claude, Codex, or the one you chose in Settings) what Git said, the repository and where to look, and brings the console forward. The agent finds where the credentials come from and which account they use, fixes or removes a broken helper, and for a sign in only you can do (a browser login, a new token, an SSH key) opens the page or gives you the exact command. It is asked never to print a token. **Open Terminal** opens your terminal in the repository, for a login you would rather type yourself. ⏎ asks the agent; Esc closes.

An agent working through the [editor API](editor-api.md) sees the same: after `pushCommits` or `fetchRemotes`, `getAppState` reports `project.git.running` while it runs and `project.git.lastFailure` (Git's words, and `signIn` with the reason) when it failed.

### Credentials

Settings ▸ Version Control ▸ **Credentials** shows, for every repository in the list, how Git signs in to its remote: the server, the credential helpers in effect (each with the file that sets it, and a mark for whether Git finds the program it calls), and a badge: **Works**, **Broken helper**, **No helper**, or **SSH keys** for a remote reached over SSH.

- **Fix Helper**, on a helper whose program Git cannot find but which is installed elsewhere: as in the sign in dialog above.
- **Check Sign In** asks the helpers which account they give for the remote, without asking you anything (the Keychain may ask whether Git may read it).
- **Save Token…** keeps a user name and a token (or password) for the remote with your system's own helper: the Keychain on the Mac (`osxkeychain`), Git Credential Manager on Windows, libsecret on Linux. When no such helper answers for the remote, SnoutCode adds it to your Git settings first (`credential.helper` in `~/.gitconfig`). The token never goes in a file SnoutCode writes, and the terminal and the agents use the same credentials.

An agent sees the same through the [editor API](editor-api.md): `getGitCredentials` reads it (never a token), and `fixGitCredentialHelper` makes the repair once you say yes. `listProjects` and `getAppState` name every repository of the list with its path, so an agent asked about one finds it without searching the disk.

### Background fetch

SnoutCode fetches the repositories in the list in the background, to count what there is to pull. It does so every 10 minutes by default. Change it in **Settings ▸ Version Control ▸ Fetch every**, from 5 to 120 minutes. See [Settings and keymap](settings-and-keymap.md).

## Annotate with Git Blame

In an editor, **Git ▸ Annotate with Git Blame** (or a right click in the gutter) shows beside each line when it was last changed and by whom, shaded by age. Click a line's annotation to select its commit here; a line's card has **Show Diff** and **Show in Git Log**, which open the commit in this view. See [Annotate with Git Blame](blame.md).

## GitHub and Finder

- **GitHub** on the toolbar, or **Git ▸ Open on GitHub**, opens the repository on github.com. Hover the button to see the address; without a GitHub remote it is greyed out.
- **Git ▸ Reveal in Finder** shows the project's folder in Finder.

## Shortcuts

| Shortcut | Action |
|---|---|
| ⌘2 | Show the Git view |
| ⌘O | Open a project or repository |
| ⇧⌘O | Check out a branch, tag or commit (outside an editor) |
| ⌘↩ | Commit (in the message field) |
| ⌘A | Select every file shown in Files (outside text fields) |
| ⌘⌫ | Move the selected files to the Trash, after asking |
| F5 | Refresh |
| ↑ ↓ | Previous or next commit, in the commit view |
| Esc | Leave the commit view, or close a file's changes or the conflict solver |
| F7, ⇧F7 | Next or previous change, in a file's changes; next or previous clash, in the conflict solver |
| ⌘J | Show or hide the agent's console |
| ⌥⇧⌘B | Annotate with Git Blame, in an editor |

See [Keyboard shortcuts](keyboard-shortcuts.md) for the full list.
