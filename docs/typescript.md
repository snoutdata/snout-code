# TypeScript and JavaScript

How SnoutCode understands TypeScript and JavaScript, Angular templates, HTML and style sheets: completion, navigation, rename, problems and formatting. It is made for Node projects (see [Node projects](node.md)), test projects such as a Playwright repository, and the scripts beside a Java project.

## Where it works

The TypeScript features work in `.ts`, `.tsx`, `.mts`, `.cts`, `.js`, `.jsx`, `.mjs` and `.cjs` files. They come from a TypeScript language server that starts when you open one of those files. Files inside `node_modules` open highlighted, without it.

There is one server per TypeScript project: the folder of the nearest `tsconfig.json`, `jsconfig.json` or `package.json` above the file, or the project's folder when there is none. It stops when you open another project in its place, or quit.

A project without Java never starts the Java engine. A project with both, such as a Spring Boot application with an `e2e/` folder of Playwright tests, runs each server for its own files.

The server uses the TypeScript version your project installs (`node_modules/typescript`), so it reports what `tsc` reports. Without one, it uses the TypeScript it comes with.

## Node

The server runs on Node. SnoutCode never needs Node on your `PATH`: it looks for the version your project asks for, in this order:

1. `.nvmrc` or `.node-version`, in the project's folder or one above it.
2. `"volta": { "node": … }` in `package.json`.
3. `"engines": { "node": … }` in `package.json`, such as `>=20`.

It then picks the newest Node that fits from the ones on your machine: the one on your login shell's `PATH`, and those installed with nvm, Volta, fnm, asdf, mise or Homebrew. A project that asks for nothing gets the newest Node found.

When none fits, a bar above the editor says which version the project needs and offers **Download**. SnoutCode then downloads that Node from nodejs.org, checks it against the release's checksums, keeps it in its own data folder, and starts the TypeScript server on it. Your shell, your `PATH` and your version manager are left as they are. **Not now** hides the bar until SnoutCode starts again; the status bar keeps saying **TypeScript: Needs Node** with the version. A Node you install yourself later is found the next time the server starts.

The first time it runs, SnoutCode installs the language server into its own data folder with that Node's npm. This takes a few seconds and needs a network connection. Your project's `node_modules` is never changed.

## What you get

- **Completion** as you type a name or a `.`, with auto imports. Press ⌃Space to open it anywhere.
- **Hover** over a name for its type and its documentation.
- **Go to Definition** (F12) and **Find References** (⇧F12).
- **Rename** a symbol across the project (F2).
- **Quick fixes** (⌥↩), such as adding a missing import.
- **Problems**: type errors and warnings show as squiggles, in the inspections widget at the editor's top right, and in the Problems window.

The status bar shows the server's state for the file in front: **TypeScript: Ready**, **Installing the language server**, **Needs Node 22** and the like.

## Finding classes and symbols

Once a file of the project is open (its TypeScript server starts with it), the searches find the project's TypeScript as they do Java:

- **Go to Class** (⌥⌘O): the project's classes, interfaces and enums, such as `CartComponent` or `AuthService`. Each row says the folder it is in.
- **Go to Symbol in Workspace** (⌘T) and **Search Everywhere** (⇧⌘A): those, and functions, methods, properties and constants too.
- **Go to Symbol in File** (⇧⌘O), **File Structure** (⌘F12) and the **Structure** window (⌘7): the symbols of the file in front.

Declarations in `node_modules` are left out, so the project's own come up.

## Formatting with Prettier

In a project that formats its code with Prettier, **Format Document** (⇧⌥F) and **Format Selection** (⌥⌘L) run the project's own Prettier instead of the language server. A project uses Prettier when it has a Prettier configuration (`.prettierrc`, `prettier.config.js` and the others Prettier reads) or names `prettier` in its `package.json`, and has the `prettier` package installed. Prettier then formats the file exactly as `prettier --write` would:

- with the project's configuration, and its `.editorconfig` where the configuration says nothing;
- with its plugins, such as `prettier-plugin-organize-imports` (unused imports go, the rest are sorted) and `prettier-plugin-tailwindcss` (classes in Tailwind's order);
- leaving alone the files `.prettierignore` names;
- for every kind of file Prettier formats: TypeScript, JavaScript, Angular templates (a `.component.html` file is read as a template), HTML, CSS, SCSS, Less, JSON, Markdown and YAML.

Prettier runs on the project's Node, and the change comes in as one edit, which ⌘Z takes back. A file Prettier cannot parse is left as it is, and a note says where Prettier stopped. Format Selection formats the statements the selection touches. A project without Prettier is formatted by its language server.

## Angular

In an Angular workspace (a folder with `angular.json`, or a `package.json` that depends on `@angular/core`, as in an Nx workspace), SnoutCode also runs Angular's own language server. It starts the first time you open one of the workspace's templates or components, and never in a project without Angular.

In a component's template (`.html`):

- **Go to Definition** (F12, or ⌘-click) on a binding such as `{{ total }}`, `(click)="save()"` or `[items]="cart"` goes to the member of the component it names. On an element or attribute of another component, such as `<app-cart>` or `[discount]`, it goes to that component, or to its input or output.
- **Completion** offers the component's members, the elements and attributes of the components it imports, and Angular's own syntax (`@if`, `@for`, pipes).
- **Hover** shows a binding's type.
- **Find References** (⇧F12) and **Rename** (F2) work from the template too.
- **Problems**: a name the component lacks, a wrong type in a binding or an unknown element show as squiggles and in the Problems window, as `ng build` reports them.

In a component's file, **Go to Definition** on `templateUrl` or `styleUrl` opens the file it names, and an inline template gets the same features as a template file. **Find References** and **Rename** on a component's member also reach the templates that use it.

The server is the release of the workspace's Angular major (the `@angular/core` in `node_modules`, else the one `package.json` asks for), so it reads templates as your compiler does, with your project's TypeScript. SnoutCode installs it into its own data folder on first use, as it does the TypeScript server. The status bar says **Angular: Loading the project** while it reads the workspace, then **Angular: Ready**.

## HTML

An HTML file outside an Angular workspace gets an HTML language server: completion of elements, attributes and their values, closing tags, hover documentation, formatting, and problems in its `<style>` and `<script>` blocks. It starts the first time you open an HTML file, and only when the machine has Node: without Node, HTML files open highlighted, with no bar asking to download one.

## Style sheets

A CSS, SCSS or Less file gets a CSS language server: completion of properties and their values, hover documentation, go to the definition of a variable or a mixin of the file, and problems such as an unknown property or a missing semicolon. Tailwind's `@apply`, `@tailwind` and `@layer` are not problems. Like the HTML server, it starts the first time you open a style sheet, and only when the machine has Node. The status bar says **CSS: Ready**.

## Highlighting

TypeScript, TSX, JavaScript, HTML, CSS, SCSS, Less and JSON files are highlighted. **Toggle Comment** (⌘/) uses `//` in TypeScript, JavaScript, SCSS and Less, `<!-- -->` around each line in HTML and templates, and `/* */` in CSS.
