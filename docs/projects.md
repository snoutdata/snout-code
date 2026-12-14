# Projects

Open a folder as your project, move between projects, and find your way around one.

## The folder is the project

The folder you open is the project, as you give it. Git finds the repository at or above it,
so you can open a whole repository or one folder inside it, such as one service of a larger
repository. The project's name is the folder's name.

A project can be one Gradle or Maven build, or hold several builds side by side, Gradle and
Maven alike. SnoutCode reads them together into one model of modules (see
[The Project view](#the-project-view), and [Maven](maven.md) for Maven builds).

SnoutCode has one window. It shows one project at a time; opening another project takes its
place.

## Open a project

Any of these opens a folder:

- File ▸ Open Project… (⌘O)
- **Open Project…** on the Welcome page
- **Open Project…** in the project menu, at the left of the title bar
- drag a folder from Finder onto the window ("Drop a folder to open it")

Any folder opens as a project, whether it is a Git repository or not. Without one, everything but
Git works as usual: the files, the editor, the language support, builds, runs and terminals. The
Git view then says so, and offers two things:

- **Initialize a Repository Here** runs `git init` in the folder, and the Git view fills in.
- **Find Repositories Inside** looks through its subfolders, 4 levels deep, and adds every
  repository it finds to your recent projects. File ▸ Find Repositories in Folder… does the
  same for a folder you choose.

If Git could not read the folder rather than finding no repository there, the Git view shows what
Git said, and **Try Again** once you have put it right. A repository owned by another user is the
usual case, such as one in WSL opened from Windows: Git refuses it until you add it with
`git config --global --add safe.directory`.

When you open another project while one is open and a tab has unsaved changes, SnoutCode asks
first: **Save**, **Don't Save** or **Cancel**.

On a remote machine, Open Project… browses that machine's folders instead. See
[Remote SSH](remote-ssh.md).

## Open a recent project

- File ▸ Recent Projects lists up to 12 projects, most recent first, then the projects of remote
  machines. **Clear Recent Projects** at the bottom empties the list. File ▸ Recent Files, below
  it, lists the open project's files; see [Recent Files](editor.md#recent-files).
- The project menu in the title bar lists the 10 most recent.
- The Welcome page lists them all, with each one's branch and when you last opened it. Type
  in **Search recent projects** to filter by name, path or host. Projects of remote machines
  are listed too: with any, the list has a heading for this Mac's projects and one for
  **Remote**. Click a remote project to connect and open it. In a window on a remote machine,
  your Mac's projects come first, then the host's, then those of other hosts; picking one of
  your Mac's closes the connection and opens it here.
- The command palette (⇧⌘P) has an "Open Recent: name" command for each.

## Clone a repository

Click **Clone Repository…** on the Welcome page. Enter the **Repository URL**, and under
**Into folder** the folder to clone it in; the dialog shows where it lands. **Clone** copies the repository and adds it
to the Git view's list. With no project open, it opens as the project; with one open, the Git view
shows the clone and the project stays (**Open as Project** in its context menu opens it). File ▸
Clone from GitHub… opens the same dialog.

**Into folder** starts at the folder of the open project. Under it, **Recent** lists the folders
your recent projects are in, the latest first: click one to clone there. **Browse…** picks any
other folder.

## Close a project

Choose File ▸ Close Project, or **Close Project** in the project menu of the title bar. If a
tab has unsaved changes, SnoutCode asks whether to save them. The project's tabs are kept for
when it opens again, and the Welcome page shows.

Closing the window quits SnoutCode, which stops the Java engine and anything it runs.

## Your tabs come back

Each project keeps its editor tabs. When you switch to another project or close it, SnoutCode
remembers its tabs; when the project opens again, they come back with the caret and the view
where they were. Files from outside the project that you opened in it come back with it too. A
project without saved tabs shows the Welcome page. SnoutCode keeps the tabs
of your recent projects only.

When you start SnoutCode, it opens the project you had open last, with its tabs, the tool
windows and their sizes, and the view (Project or Git) you closed it on. The first time, it opens
on the Project view. If you quit on a project of a remote machine, SnoutCode connects again and
opens that project once the window shows (see [Remote SSH](remote-ssh.md#connect)).

## Create a new project

Choose File ▸ New Project…, or **+ New Project** above the tiles of the Welcome page. The dialog makes a Gradle
or Maven project, or a Playwright project of end-to-end tests, and opens it.

![The New Project dialog for a Spring Boot project](images/projects-new-spring.png)

*A Spring Boot project: its name, folder, build and coordinates.*

1. Pick the kind of project:
   - **Java**: an application built by Gradle or Maven. SnoutCode writes it itself, so it needs
     no network.
   - **Spring Boot**: from start.spring.io, with the versions and dependencies it offers.
   - **Playwright**: end-to-end tests in TypeScript for an application you reach by its
     address. SnoutCode writes it itself; see [below](#a-playwright-project).
2. Fill in the **Name** and the **Location**. **Choose…** picks the folder. The dialog shows
   the folder the project goes in. By default it goes beside the project you opened last, or
   in your home folder.
3. Under **Build**, pick the **Build tool**: **Gradle Kotlin** or **Gradle Groovy** (the build
   script's language), or **Maven**; and the **Java** version. A Java project can target Java 25, 21, 17, 11 or 8. A Spring Boot project offers
   the Java and **Spring Boot** versions start.spring.io lists.
4. Under **Coordinates**, set the **Group**, **Artifact** and **Package**. Left empty, the
   artifact comes from the name and the package from the group and artifact.
5. Leave **Create a Git repository** checked to run `git init` in the new folder.
6. For a Java project, click **Create**. For Spring Boot, click **Next**, choose the
   dependencies (search them, or pick them from their groups), then click **Create**.
   **Previous** goes back.

![Choosing the dependencies of a Spring Boot project](images/projects-new-dependencies.png)

*The dependencies of a Spring Boot project, picked from their groups.*

The dialog says what is wrong while it cannot create the project, for example "Give the
project a name." or a folder that already exists and is not empty. Esc or **Cancel** closes it.

A Java project gets a `settings` and `build` script, a `Main` class with a test (JUnit 5), a
`.gitignore` and the Gradle wrapper, so `./gradlew` builds it. With Maven, it gets a `pom.xml`
instead (the Java level, JUnit 5 and Surefire) and no wrapper: SnoutCode runs Maven itself
(see [Maven](maven.md)). A Spring Boot project with Maven has Spring Boot's parent POM and its
Maven plugin, as start.spring.io makes it.

When start.spring.io cannot be reached, the dialog says so and lists the dependencies
SnoutCode knows itself. **Try Again** asks start.spring.io again. The project is then made from
SnoutCode's own template; Gradle downloads Spring Boot once there is a network. If creating
fails while start.spring.io is unreachable, **Create Without the Network** makes it from the
template.

### A Playwright project

A Playwright project asks for its **Name**, **Location** and the **Application URL**: the address
the tests open, such as `https://staging.example.com`. It has no build or coordinates. Left empty,
the address is `http://localhost:8080`.

It gets a `package.json` that depends on `@playwright/test`, a `playwright.config.ts` that tests
in Chromium, Firefox and WebKit and keeps a trace, a screenshot and a video of each failure, a
first test in `tests/home.spec.ts`, a `tsconfig.json` and a `.gitignore`. The config reads the
address from the `BASE_URL` environment variable when it is set, so the same tests can run
against another environment.

It opens with a bar offering to install its packages, then its browsers. See
[Playwright projects](playwright.md).

## The Project tool window

Show the Project tool window with ⌘1, View ▸ Project, or the Project icon at the top of the
left stripe. ⌘2 shows the Git view instead (see [Git](git.md)).

The name at the top of the tool window switches between two views:

- **Project**: the project as its Gradle or Maven model has it.
- **Files**: the plain file tree of the folder.

SnoutCode remembers which one you chose. The buttons on the right of its header:

- **Select Opened File** shows the file of the tab in front.
- **Collapse All** closes every folder.
- **Hide** hides the tool window.

All three are also in View ▸ Tool Window Actions and the command palette (**Select Opened File**, **Collapse the Project Tree**, **Hide the Side Panel**).

The tool windows open as you left them, each keeping its share of the window: a panel that took a third of the window's width takes a third again, in a window of any size.

### The Project view

![The Project view of a multi-module build](images/projects-project-view.png)

*The `ledger` build: its modules `api`, `app` and `core`, the Gradle scripts and the libraries.*

The Project view shows:

- **The project's folder**, with its path.
- **Its modules**, one per Gradle project or Maven module. A module's note names its build when that differs
  from its name, and the modules it uses. A module whose build failed to sync this time shows
  a warning, and the last model that synced.
- **Shared folders**, marked "shared": source folders that several modules compile. The
  tooltip names them.
- **Builds that did not sync**, with their Gradle or Maven version and the reason. See
  [Troubleshooting](troubleshooting.md).
- **Gradle Scripts**: every build's settings, build and applied scripts. For a Maven project
  the node is **Maven Files**: the POMs, `.mvn/maven.config` and the wrapper's properties; a
  project with both is **Build Files**.
- **External Libraries**: the JDK and the libraries, down to their packages and classes. A
  library with sources says "sources". Click a class to open it read only.

Source folders have their own icons and colours: sources, test sources, resources, test
resources, generated sources, and excluded folders. Hover over a folder to see which it is.

Until the build model has been read, the Project view shows the plain file tree with the
note "Reading the build model". If the model cannot be read, the note says why. See
[Gradle](gradle.md) and [Maven](maven.md) for syncing.

### The Files view

The Files view shows the folder's files as they are on disk. Files made or deleted elsewhere
show up at once. Its first row is the project's folder, with its path: click it to fold the
whole tree away. A folder with its own `package.json` (a package of a Node project) is drawn
as a module, in bold.

In both views:

- Files carry their Git state in colour: modified, added, untracked or conflicted.
- What `.gitignore` leaves out is dimmed.
- One click shows a file in the preview tab, which the next preview replaces. A double click
  keeps it open in a tab of its own.
- Right click a file for **Open**, **Reveal in Finder**, **Open in External Terminal**,
  **Copy path** and **Reload from Disk**; a folder has the last four. Open in External Terminal
  opens the terminal app of your choice at the folder (a file's own folder); see
  [Terminal](terminal.md#open-in-external-terminal). Reload from Disk reads the project's
  folders and open files again, for changes made outside SnoutCode; see
  [When a file changes on disk](editor.md#when-a-file-changes-on-disk).
- Right click a file or folder and choose **Move to Trash** to delete it. See
  [Delete a file or folder](#delete-a-file-or-folder).

### Delete a file or folder

Right click a file or folder in either view and choose **Move to Trash**. SnoutCode asks first,
naming what goes; click **Move to Trash** to confirm. You can still get it back from the Trash.

Hold Shift while you click the menu entry to delete it permanently instead: the entry reads
**Delete Permanently**, and so does the dialog. A folder goes with everything in it, and it
cannot be undone. Where the machine has no Trash (some remote machines), the entry is
**Delete** and always deletes permanently, after asking.

- ⏎ never confirms a delete. Click the button, or press ⌘⌫ (Ctrl+Backspace on Windows and
  Linux); Esc cancels.
- The project's own folder has no delete entry.
- A tab open on a deleted file stays open; close it, or saving it writes the file again.
