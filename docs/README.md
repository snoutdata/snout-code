# SnoutCode user guide

SnoutCode is a native IDE for Java, Gradle, Maven and Spring Boot, for TypeScript and JavaScript projects on Node, and for end-to-end tests written with Playwright in TypeScript, on macOS, Linux and Windows, with Git and coding agents (Claude Code, Codex, opencode, Amp, your own) built in. These pages show how to use each part of it.

## Start here

- [Getting started](getting-started.md): install SnoutCode, the first launch and its quick tour, and the Java it needs (none, to start).
- [SnoutCode on Linux](linux.md): the .deb and the Arch Linux package, the menus in the window, the Linux keys, and where settings live.
- [SnoutCode on Windows](windows.md): the Microsoft Store or the installer, the menus in the window, the keys, the terminals, and where settings live.
- [Projects](projects.md): open, close and reopen projects, the Project view, and the New Project wizard.
- [Updates](updates.md): how SnoutCode keeps itself up to date: the download in the background, Restart and Later, what is checked before anything is installed, and how each system differs.
- [Settings and keymap](settings-and-keymap.md): every setting, a project's own settings (`.snout/settings.json`), settings as JSON with completion and checks, changing shortcuts, and what SnoutCode restores when it starts.
- [Keyboard shortcuts](keyboard-shortcuts.md): every shortcut, by area.
- [Tool windows and menus](tool-windows.md): the tool windows around the editor, their headers and empty states, and the Build and Tools menus.

## Writing code

- [Editor](editor.md): tabs, new and outside files, editing, finding and replacing text across files, finding files, Search Everywhere and the command palette.
- [Searching](search.md): what every search box understands (word starts, `*`, folders, a line to open at), and the order results come in.
- [Java](java.md): completion, navigation, find references, rename, quick fixes, formatting, problems, and the engine's readiness.
- [Scala](scala.md): highlighting, completion, navigation, rename and problems in Scala files, through Metals, for Gradle builds that mix Java and Scala.
- [TypeScript and JavaScript](typescript.md): completion, navigation, rename and problems for Node projects, test projects such as Playwright repositories, and the scripts beside a Java project, and the Node they run on; Angular templates that reach their components; HTML and style sheets; Go to Class and Go to Symbol in TypeScript; formatting with the project's Prettier.
- [Playwright projects](playwright.md): a repository of Playwright tests as a project of its own: the packages and browsers its tests need, steps recorded into a spec and locators picked from the page, runs followed live in the Tests window, breakpoints in the test code, environments, traces and screenshot comparisons, and the runs kept.
- [Cypress](cypress.md): a package's Cypress specs in the Cypress window, each with how it last went; runs followed in the Tests window in the browser and environment picked; and a fix a click away when a run goes wrong, such as Cypress's browser crashing.
- [The Browser window](browser.md): a web page beside the code in a real browser, and the browsers of Playwright and Cypress runs shown live.
- [Spring](spring.md): beans and injections, endpoints, the Spring window, and `application.yml` and `application.properties` help.

## Building and running

- [Gradle](gradle.md): syncing builds, the Gradle window, tasks, build problems, JDKs and Gradle daemons.
- [Maven](maven.md): Maven builds without a Maven install: reactors, parents, BOMs and profiles, the Maven window, goals, tests, and POM editing.
- [Project Settings](project-settings.md): the project's JDK, modules, source sets, dependencies and their conflicts, the JDKs on your machine, and the facets SnoutCode found.
- [Run and debug](run-and-debug.md): run configurations, the Run window, tests, and the debugger.
- [Node projects](node.md): a `package.json` project's scripts as run configurations, for every package of a workspace, script files run on the project's Node (TypeScript too), Vitest and Jest tests in the Tests window, breakpoints through js-debug, and attaching to a Node started elsewhere.
- [Processes](processes.md): what SnoutCode runs on your machine, and how to stop it.
- [Supported versions and performance](versions-and-performance.md): the Gradle and Maven versions and JDKs SnoutCode supports, what it shows for a build outside them, how long opening a project takes, and the scripts that check both.

## Working with others and with agents

- [Git](git.md): the Git view, its panes and dialogs, a file's history, resolving conflicts, and what to do when Git cannot sign in.
- [Annotate with Git Blame](blame.md): who changed each line and when, beside it; a line's commit, earlier revisions, and who wrote each class and method.
- [Coding agents](agents.md): Claude Code, Codex, opencode, Amp or your own agent in the console; watching it write in its colour, sending it the selection, who wrote which lines, and reviewing its changes by prompt in the Agent Changes window.
- [The API for agents](editor-api.md): how an agent in the console works the whole window through an Agent Skill, a UTCP manual and plain HTTP, what it asks you first, and the tokens that saves over an MCP server.
- [Terminal](terminal.md): the Terminal tab and the console as terminals: keys, scrollback, find, links, and the terminal engine (Built-in or Ghostty).
- [Remote SSH](remote-ssh.md): keep the window on your Mac and work on a Linux machine over SSH.

## Helping out

- [Translating SnoutCode](translating.md): correct a translation or add a language, with or without writing code.

## When something goes wrong

- [Error reports](error-reports.md): what SnoutCode sends when it crashes, what it never sends, and how to turn reports off.
- [Troubleshooting](troubleshooting.md): logs, the Java engine's status, and common problems, such as Ghostty unavailable.
