# The editor

How to open, edit, find and move around files in SnoutCode.

## Open a file

- Click a file in the Project view. A single click opens it in a preview tab, whose name is in italics. The next file you click takes the preview tab's place.
- Double click the preview tab, or edit the file, to keep it open.
- Press ⌘P (File ▸ Go to File…) and type part of the file's path. See [Go to File](#go-to-file).
- File ▸ Open File… shows the system's file dialog: pick one or more files, from the project or from anywhere else, and each opens in a tab. The project stays as it is.
- Pick one of the project's files you opened lately under File ▸ Recent Files, or press ⌘E for all of them with a search box. See [Recent Files](#recent-files).

### New files

- **New File** (⌘N, File ▸ New File) opens an empty tab named Untitled-1 (then Untitled-2, and so on) to type in at once. It has no name until you save it: ⌘S shows the system's save dialog, starting in the project's folder, and the tab then becomes that file, with its language's colours and features. Cancel the dialog and the tab stays unsaved.
- An Untitled tab with nothing in it closes without asking. One with text asks first, as any tab with unsaved changes does.
- Untitled tabs come back with the project, text and all, until you save or close them.
- **New Project File…** (File ▸ New Project File…) asks for the new file's path in the project first, makes it on disk, and opens it.

### Files outside the project

A file from anywhere else (File ▸ Open File…, a double click in Finder, a drag onto the app) opens in a tab beside the project's files, and the project stays as it is. Its tab shows its folder after its name, dimmed, and its tooltip and the breadcrumbs show its whole path. Point at any tab to see its file's path.

![Tabs of a file deleted on disk, a file outside the project and an Untitled file](images/editor-loose-files.png)

SnoutCode highlights Java, Kotlin, Groovy (Gradle scripts and `Jenkinsfile`), TypeScript (`.ts`, `.tsx`), JavaScript (`.js`, `.mjs`, `.cjs`), JSON, YAML, XML and `.properties` files. Other files open as plain text.

Java files of a Gradle build also get the language features described in [Java](java.md).

## Work with tabs

- **Save** with ⌘S (File ▸ Save). A dot on the tab means the file has unsaved changes.
- **Close** a tab with ⌘W (File ▸ Close Tab), with the × that shows when the pointer is over the tab, or with a middle click. A tab with unsaved changes asks first: Save, Don't Save or Cancel.
- **Reopen** the tab you closed last with ⇧⌘T (File ▸ Reopen Closed Tab); again for the one before it. Switching projects starts the list again.
- **The ⋮ button** at the right end of the tab bar has **Recent Files**, **Go to File…**, **Close All Tabs**, **Close Unmodified Tabs** (those without unsaved changes, pinned tabs aside) and **Reopen Closed Tab**.
- **Reorder** tabs by dragging them. Drop a tab on another tab group to move it there.
- **Right click** a tab for **Pin Tab**, **Close**, **Close Others**, **Close Tabs to the Left**, **Close Tabs to the Right** and **Close All**, **Keep Open** for a preview tab, and **Reload from Disk**, **Copy Path**, **Reveal in Finder** and **Open in External Terminal** (at the file's folder).
- **Pin** a tab (right click ▸ Pin Tab) to keep it at the front of the tab bar. A pinned tab shows a pin where the × would be; click the pin, or choose **Unpin Tab**, to unpin it. Close Others and Close Tabs to the Left or Right leave pinned tabs open; **Close All** closes them too, and **Close All but Pinned** (shown while a tab is pinned) closes the rest. Pinned tabs stay pinned when the project opens again.
- **Split** with ⌘\ (View ▸ Split Editor Right). The file in front opens a second time in a new group to the right. Both views show the same text: what you type in one shows in the other.

The tab bar also shows what an agent is doing with a file: a badge with the number of changes Claude Code proposes, the agent's dot (pulsing while it writes there), or a dot in its colour while its changes wait for review. See [Coding agents](agents.md).

Every tab closes, the last one too (×, ⌘W, a middle click). With no tab open, the editor shows the ways to a file with their keys (Go to File ⌘P, Recent Files ⌘E, Search Everywhere ⇧⌘A, Find in Files ⇧⌘F, New File ⌘N, Open File) and the files you opened lately.

### Tabs come back with the project

Each project keeps its editor tabs. When you open the project again, its tabs come back with the caret and scroll position they had, files from outside the project included. A tab whose file has been deleted since closes by itself. See [Settings and keymap](settings-and-keymap.md).

### When a file changes on disk

SnoutCode checks open files for changes made elsewhere, such as by Git, a build or Claude Code.

- A tab without unsaved changes takes the new text at once, and the caret stays where it was.
- A tab with unsaved changes shows a bar: "This file changed on disk, and this tab has unsaved changes." Choose **Reload from disk** to take the new text, or **Keep my changes** to keep yours. Saving then writes your text.
- A file deleted on disk (in Finder, by Git, by a tool) keeps its tab and its text. The name is struck through, marked **deleted**, and the tab has unsaved changes: save it to write the file again, or close it (it asks first). If the file comes back as it was, the mark goes.

SnoutCode looks every few seconds. To look now, choose **File ▸ Reload All from Disk**, or **Reload from Disk** on the right-click menu of a tab or of the Project view. Every open tab looks at its file at once (as above), the Project and Files views read their folders again, and the Git state of the files is read again. While it runs, the status bar shows it at the bottom right as a background task with a thin progress bar, then says for a moment how many files changed on disk. It is in the command palette too.

## What the editor shows

- **Git marks** in the gutter, beside the line numbers: lines added, changed and removed since the last commit. They update as you type.
- **Matching brackets**: the bracket at the caret and its match are framed.
- **Annotations**: right-click the gutter and choose **Annotate with Git Blame** for a column, left of the line numbers, of who changed each line and when. Java and Kotlin files show who wrote each class and method after its line. See [Annotate with Git Blame](blame.md).
- **The status bar**, for the tab in front: where the file sits in the project, the caret's line and column, how much is selected, the line endings (LF or CRLF), the encoding and the indentation (for example `4 spaces` or `Tab, 4`). A lock means the file is read only, such as a library class.

The indentation of a file is read from its own text. A file that shows none gets the tab size from Settings ▸ Editor.

## Edit text

| Command | Shortcut | Menu |
|---|---|---|
| Undo | ⌘Z | Edit ▸ Undo |
| Redo | ⇧⌘Z | Edit ▸ Redo |
| Toggle Comment | ⌘/ | Edit ▸ Toggle Comment |
| Duplicate Line | ⌘D | Edit ▸ Duplicate Line |
| Move Line Up | ⌥↑ | Edit ▸ Move Line Up |
| Move Line Down | ⌥↓ | Edit ▸ Move Line Down |
| Indent, Outdent | ⌘], ⌘[ | |
| Add a caret above, below | ⌥⌘↑, ⌥⌘↓ | |

- **Toggle Comment** comments the selected lines out with the language's line comment (`//` in Java, Kotlin, Groovy, TypeScript and JavaScript, `#` in YAML and properties files), or back in when they all are.
- **Duplicate Line** copies the selection after itself, or the caret's line below it.
- **Move Line Up** and **Move Line Down** move the selected lines, and the selection with them.

Each of these is one step that Undo takes back.

Right click in the editor for a menu with Cut, Copy, Paste, Select All and Send Selection to Claude. In a Java file it also has Go to Definition, Show Context Actions… and a **Refactor** submenu (Rename Symbol…, Extract Method, Extract Variable, Extract Constant, Extract Field and Inline), and Run and Debug for what the caret is in. Each item shows its icon and, on the right, its shortcut. The arrow keys move through the menu (→ opens a submenu), ↩ picks an item and Esc closes it.

![The editor's right-click menu](images/editor-context-menu.png)

## Hover

Rest the pointer on a name or a problem for its card: the problem with its fix first, then what the name is (see [Java](java.md#hover) and [Quick fixes](java.md#quick-fixes)). In a settings file, the card describes the setting.

Settings ▸ Editor ▸ Hover says when the card shows:

- **After a delay** (the default): once the pointer rests on the name for the delay, 500 ms unless you change it.
- **Only while ⌘ is held**: resting shows nothing.

Either way, holding ⌘ shows the card at once, with the name underlined as a link to its declaration (⌘-click goes there). The card stays while the pointer moves onto it, so you can click its buttons. It goes when you type, scroll or move away. ⌥↩ shows the actions at the caret whatever the setting.

![Settings ▸ Editor, with the hover's settings](images/settings-and-keymap-editor.png)

## Find and replace in a file

- Press ⌘F (Edit ▸ Find) to find in the file in front.
- Press ⌥⌘F (Edit ▸ Replace) to find and replace.

In the find bar, ↩ goes to the next match, ⇧↩ to the previous one, and Esc closes it. In replace mode you can replace the current match or all of them.

## Find in Files

Press ⇧⌘F (File ▸ Find in Files…, or Edit ▸ Find in Files…) to search the text of the project's files. The text selected in the editor in front, if any, is filled in.

- Type what to look for. The search runs once you pause typing. A `*` next to a letter or digit stands for whatever is on the line there (`get*Name`); any other `*` is searched as written (`java.util.*`). See [Searching](search.md#wildcards-in-find-in-files).
- The buttons right of the field match case (**Aa**), only whole words, and treat the text as a regular expression.
- Pick where to look: the whole **Project**, a **Module** (the one of the file in front at first; **Choose…** picks another), a **Directory** (the folder of the file in front at first, from the project's folder), or the **Open Files**.
- The **file mask** narrows the files by name: `*.java, *.kt` takes those, `!*Test.java` leaves those out. A pattern with a `/` is matched against the path, such as `src/main/**`.
- Files that `.gitignore` excludes are left out, and so is the `.git` folder. A file open in an editor is searched as the editor has it, unsaved changes included.

The matches show as a tree, grouped by file, the most relevant files first: the project's own code before its tests and what a build made, files named after the text, exact matches, then open files. See [Searching](search.md#the-order-of-find-in-files). Click a file's arrow to fold it. Under the tree, the lines around the match picked. Use ↑ and ↓ to pick a match, and ↩ (or a double click) to open the file at that line. Esc closes the window.

At most 5,000 matches are shown; the line at the bottom says when there were more.

## Replace in Files

Press ⇧⌘R (File ▸ Replace in Files…, or Edit ▸ Replace in Files…), or click the replace button in Find in Files, to replace text across the project. Everything Find in Files does works the same, with a second field for what to put in place of each match.

![Replace in Files](images/editor-replace-in-files.png)

*`ProductNotFound` renamed in the Java files, its test left out.*

- Each match shows struck through, with what replaces it after it. The preview under the tree shows the change the picked row makes, as removed and added lines.
- Every match and every file has a tick box. Untick what should stay as it is; a file's box ticks or unticks all its matches.
- With a regular expression, the replacement can name the groups of the match: `$1`, `${name}`. `$$` is a dollar sign.
- **Replace All** (⌘↩ in a field) replaces every ticked match. **Replace Selected** replaces only the picked match, or the ticked matches of the picked file.

Files are written where the project is, so a project on a remote machine (see [Remote SSH](remote-ssh.md)) works the same. A file open in an editor takes the new text at once, as an edit of its own: ⌘Z in that editor takes it back. It is saved, unless it had unsaved changes before, in which case it stays unsaved. A file that changed since the search is left alone, and the line at the bottom says so.

**Edit ▸ Undo Replace in Files** puts every file of the last replacement back as it was, in one step. A file changed again since is left as it is.

## Go to File

Press ⌘P (File ▸ Go to File…) and type part of a file's path. The starts of words find the words (`tc` finds `TokenController.java`), a `*` or `?` stands for whatever is there (`token*.ja`), a `/` names folders (`web/app`), and `Order.java:120` opens at line 120. The best matches come first, the files you opened lately first among equals, and the letters that matched are highlighted. See [Searching](search.md) for everything you can type and how results are ranked. ↑ and ↓ pick, ↩ opens, Esc closes.

The files of source folders the build compiles from outside the project folder are listed too. A Gradle build whose `sourceSets` name `../core/src/main/java` shows that folder's files as `../core/src/main/java/...`, once its model is read. Find in Files searches them as well.

## Recent Files

File ▸ Recent Files lists the 15 files of the open project you opened lately, the latest first. A file whose name another one in the list shares shows its folder too, as `Main.java (app)`. **Recent Files…** (⌘E) at the bottom opens the whole list with a search box, and **Clear Recent Files** empties it for this project. The list is kept with your settings, so it is there the next time you start SnoutCode, and each project keeps its own.

## Go to Line

Press ⌘L (Edit ▸ Go to Line…) in an editor and type a line number, such as `120`, or a line and a column, such as `120:5`. ↩ moves the caret there.

## Where a jump lands

Going to a declaration, a usage or an implementation, to a line, or to a place a search or a tool window lists brings the place to the middle of the view, unless it already shows well clear of the top and bottom. The word there lights up for a moment, then fades, so your eye finds it.

When ⌘-click has nothing to show (no usages, no declaration), its note shows at the caret; the hover card of the word you clicked stays away until the pointer moves to another word.

## Back and Forward

Navigate ▸ Back (⌥⌘←) returns to where the caret was before the last jump, across files, and Navigate ▸ Forward (⌥⌘→) goes again. On Linux and Windows the keys are Ctrl+Alt+← and Ctrl+Alt+→. The mouse's side buttons do the same. A jump is going to a declaration, usage or implementation, Go to Line, or opening a place from a search, the Structure window or another tool window. A new jump after going back clears what Forward had. Give them other keys on Settings ▸ Keymap, where they are **Back** and **Forward** (see [Keymap](settings-and-keymap.md#keymap)).

## Go to Symbol

Symbols come from the language servers: the Java engine for the Java files of a Gradle build, and the TypeScript server for TypeScript and JavaScript (once a file of the project is open, as its server starts with it). See [TypeScript and JavaScript](typescript.md#finding-classes-and-symbols).

- **Go to Class** (⌥⌘O, Navigate ▸ Go to Class…): classes of the project, its libraries and the JDK, by name; in TypeScript, the project's classes, interfaces and enums. See [Java](java.md#go-to-class).
- **Go to Symbol in Workspace** (⌘T, Navigate ▸ Go to Symbol in Workspace…): classes, methods and fields of the whole project, by name.
- **Go to Symbol in File** (⇧⌘O in an editor, Navigate ▸ Go to Symbol in File…): the symbols of the file in front.
- **File Structure** (⌘F12 in an editor, Navigate ▸ File Structure…) and the **Structure** window (⌘7) show the file's symbols as a tree. See [Java](java.md#the-structure-of-a-file).

Outside an editor, ⇧⌘O checks out a branch instead. See [Git](git.md).

## Search Everywhere

Press ⇧⌘A (File ▸ Search Everywhere…), or click the magnifier at the right of the title bar. One box finds both files of the project, as Go to File does, and the matching symbols of its Java code, which follow the files.

![Search Everywhere](images/editor-search-everywhere.png)

*Search Everywhere for `Order`: the files first, then the classes.*

## Command palette

Press ⇧⌘P (File ▸ Command Palette…) and type part of a command's name. Every command is listed with the shortcut it has where the keyboard is now. Your recent projects are commands too, as `Open Recent: shop`. ↩ runs the command.

![The command palette](images/editor-command-palette.png)

*The command palette: the Go to commands, with their shortcuts.*

## Markdown preview

A Markdown file (`.md`) can show its text rendered as it reads: headings, lists, tables, code blocks, quotes, links and images.

- Press ⇧⌘V (View ▸ Markdown Preview) to show the preview in place of the text, and again to go back to the text.
- The three buttons at the top right of a Markdown tab choose **Editor only**, **Editor and preview** (side by side, the text on the left) and **Preview only**.
- The preview follows the text as you type, before you save.
- You can select and copy text in the preview.
- Images given by a relative path, such as `![](images/chart.png)`, are read from beside the file.
- Click a link to another file, such as `[the plan](plans/plan.md)`, to open that file in a tab. A relative path starts from the folder of the file you are reading. A web address opens in your browser.

![A Markdown file and its preview, side by side](images/editor-markdown-preview.png)

## Zoom, soft wrap and whitespace

- **Zoom In** (⌘= or ⌘+), **Zoom Out** (⌘-) and **Actual Size** (⌘0), in the View menu, change the font size of every editor by one point, from 8 to 32. The size is kept for next time.
- **Soft Wrap** (⌥Z, View ▸ Soft Wrap) wraps long lines in the tab in front, or stops wrapping them.
- **Parameter Name Hints** (View menu) shows or hides the names of the parameters that literal arguments are passed to, in Java files. See [Java](java.md#parameter-name-hints).
- Settings ▸ Editor has **Soft wrap long lines**, **Show whitespace** and the parameter name hints for all editors, and the editor font and size are under Settings ▸ Appearance. See [Settings and keymap](settings-and-keymap.md).

Every shortcut on this page can be changed. See [Keyboard shortcuts](keyboard-shortcuts.md).
