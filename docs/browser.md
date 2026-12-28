# The Browser window

A web page beside your code, in a real browser, and the browsers of your Playwright and Cypress runs shown live while the tests act in them.

Its button, the globe, is on the right stripe. **View ▸ Show the Browser Window** opens it too, and it [moves to another dock](tool-windows.md#move-a-tool-window) as any tool window does.

This window is new, and some of it is still missing: see [What it does not do yet](#what-it-does-not-do-yet).

## Open a page

Type an address and press Enter. `localhost:3000`, `:3000` and `3000` all open the application on that port of your machine, and `example.com` opens that site. Only web addresses open: a file's path does not.

The page is live: click it, scroll it and type in it, accents included. While it loads, a bar slides along its top. When a page asks something in a dialog, the question shows in a line above the page, with its buttons.

| Keys | What they do |
|---|---|
| F5 (also Ctrl+R on Linux and Windows) | Reload |
| ⌘[ and ⌘] | Back and Forward |
| ⌘L | Go to the address |
| ⌘C, ⌘X, ⌘V | Copy, cut and paste |

On Linux and Windows, Ctrl takes the place of ⌘. While you type in a page, the keys that edit text are the page's: ⌘⌫ deletes to the start of the line there, and never moves a file to the Trash.

## The browser it uses

SnoutCode uses a browser that is on your machine, the first of these it finds: Google Chrome, Microsoft Edge, the Chromium that Playwright downloaded, Chromium, Brave. To use another one built on Chromium, set the environment variable `SNOUT_BROWSER` to its program before starting SnoutCode.

It runs without a window of its own and with an empty profile, so your bookmarks, history and sign-ins are not in it. The profile is deleted when the browser ends, so you sign in again the next time. The browser ends when you quit SnoutCode; if SnoutCode crashes, the next start ends the browser that was left.

## Watch your tests

1. Turn on **Watch Tests** in the Browser window.
2. Run Playwright or Cypress tests as you always do: from the Tests window, a run icon, or the title bar.

The Browser window comes forward and shows each browser of the run as the tests act in it. Playwright has one for each worker, side by side. When the run ends, each keeps its last picture. **Page** and **Tests**, above the picture, switch between your page and the run.

It applies to the runs you start after turning it on. It is not the **Watch** button of the Tests and Cypress windows, which runs the tests with their own browser windows open.

- **What can be watched:** Chromium, Chrome and Edge, and the Electron that Cypress comes with.
- **What cannot:** Firefox and WebKit, which run as usual, and a Playwright run you are debugging.
- **What it changes in the run:** Playwright's Chromium is started with a debugging port of its own, beside the launch options of your configuration. If it does not start that way, it starts again exactly as your project asks. Cypress is given a debugging port through the variables it has for that.

## What it does not do yet

- The mouse pointer keeps its shape over links and text fields.
- A link that opens a new tab opens in the same one.
- Pasting puts the text in, but the page is not told it was pasted.
- Downloads and the browser's developer tools are not there.
