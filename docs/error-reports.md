# Error reports

When SnoutCode crashes, it sends a report of the crash so that it can be fixed, even when nobody
writes in about it. Reports are on by default, and one setting turns them off.

## What a report holds

- The crash's message and where in SnoutCode's code it happened: the backtrace, its thread, and
  the version of SnoutCode.
- The system: its name and version, the processor's kind, and how much memory the machine has.

A crash message describes SnoutCode's own state. Now and then it quotes a little of the text it
was working on, such as the few characters around a place it could not cut a line at. Your home
folder in a message, and in the paths of the program files SnoutCode had loaded, is written `~`.

## What it never holds

- Your project's files, settings or Git history.
- The machine's name, your account name or your IP address.
- What you typed or clicked before the crash.

Only a crash sends a report. SnoutCode does not report how you use it.

## Turning it off

**Settings ▸ Appearance ▸ Error reports ▸ Send error reports** stops all reports, from the moment
you apply it. As JSON, that is `"error_reports": false` (see
[Settings and keymap](settings-and-keymap.md)).

Turned on or off, every crash is still written to `panic.log` on your own machine (see
[Troubleshooting](troubleshooting.md#logs)), to send with a bug report if you choose.

## Which builds report

Only SnoutCode's own releases send reports, wherever you installed them from.
A build from the source sends none, unless it is started with
`SNOUT_ERROR_REPORTS=1` set, for trying reports out.
