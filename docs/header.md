# File headers

vfl writes a comment header at the top of each VHDL, Verilog and SystemVerilog file, from
a template in `vfl.toml`, and fills it from git: the project, the file, its original author,
its last editor, the dates and the history of the file, one commit per line. Running it
again brings the header up to date and keeps what you wrote in it (a description, lint
waivers).

Git runs only when a header is asked for (the `vfl header` command, the editor action, or
on save when you turn that on): never while typing, formatting or linting.

The keys are listed in the [configuration reference](configuration.md#header).

## Quick start

1. Add a template to `vfl.toml`:

   ```toml
   [header]
   template = """
   -- Project         : {project}
   -- File            : {file}
   -- Original author : {author} <{email}>
   -- Last edited by  : {editor} <{editor_email}>
   -- Description     :
   -- History         :
   {history}
   """
   ```

2. Update the headers of every file of the project, from its root folder:

   ```sh
   vfl header
   ```

   Or one file at a time from the editor: **Insert or update file header** (VS Code: the
   command palette or the Source Action menu; Notepad++: *Plugins > vfl*; Zed and other
   LSP editors: the code action `source.vfl.header`).

3. Check in CI that no header is out of date:

   ```sh
   vfl header --check
   ```

## A complete example

`vfl.toml`:

```toml
[header]
template = """
-- ---------------------------------------------------------------------------
-- Project         : {project}
-- File            : {file}
-- Original author : {author} <{email}>
-- Created         : {created}
-- Last edited by  : {editor} <{editor_email}>
-- Modified        : {modified}
-- Copyright (c) {year} Example Corp
-- Description     :
-- Lint waivers    :
-- History         :
{history}
-- ---------------------------------------------------------------------------
"""
project = "Example SoC"
date_format = "%d/%m/%Y"
history = "--   {date}  {hash}  {author}  {subject}"

[lint]
ignore_file_zone = '(?i)lint waivers\s*:'
```

`rtl/uart_tx.vhd`, created by Ada as `rtl/uart.vhd`, then renamed and changed by Bob, after
`vfl header`:

```vhdl
-- ---------------------------------------------------------------------------
-- Project         : Example SoC
-- File            : uart_tx.vhd
-- Original author : Ada Lovelace <ada@example.com>
-- Created         : 05/01/2026
-- Last edited by  : Bob Martin <bob@example.com>
-- Modified        : 30/06/2026
-- Copyright (c) 2026 Example Corp
-- Description     :
-- Lint waivers    :
-- History         :
--   30/06/2026  f04d0e8  Bob Martin  Add parity
--   12/03/2026  13c544b  Bob Martin  Rename to uart_tx
--   05/01/2026  599b0fd  Ada Lovelace  UART transmitter
-- ---------------------------------------------------------------------------

library ieee;
use ieee.std_logic_1164.all;
```

The history follows the rename, so the original author is still Ada.

Bob then fills in the description, waives a rule for the whole file and commits. The next
`vfl header` keeps both and only rewrites the fields and the history:

```vhdl
-- Last edited by  : Bob Martin <bob@example.com>
-- Modified        : 01/12/2026
-- Copyright (c) 2026 Example Corp
-- Description     : UART transmitter, 8N1
--   with optional parity
-- Lint waivers    :
-- vfl-ignore-file style/line-length : long generated tables
-- History         :
--   01/12/2026  6537245  Bob Martin  Add file header
--   30/06/2026  f04d0e8  Bob Martin  Add parity
--   12/03/2026  13c544b  Bob Martin  Rename to uart_tx
--   05/01/2026  599b0fd  Ada Lovelace  UART transmitter
```

## The template

`template` is the header, one `--` comment line per line. A line can hold fields, written
`{name}`, and one line can be `{history}` alone, which becomes one line per commit. An
unknown `{name}` is written as is. Empty `template`: no header, and the command and the
action do nothing.

| Field | Value |
|-------|-------|
| `{project}` | `[header] project`, or the name of the project root folder when it is empty |
| `{file}` | The file name: `uart_tx.vhd` |
| `{path}` | The path from the project root, with `/`: `rtl/uart_tx.vhd` |
| `{author}` | The original author: the author of the first commit of the file (renames followed), or the git user when the file has no commit yet |
| `{email}` | The original author's email |
| `{created}` | When the file was created: the date of its first commit (renames followed), or before that its creation date on disk (today where the file system does not keep one) |
| `{editor}` | The last editor: the author of the last commit of the file, or the git user when the file has changes since that commit (on disk or in the editor) |
| `{editor_email}` | The last editor's email |
| `{modified}` | The date of the last commit, or today when the file has changes since |
| `{date}` | Today |
| `{year}` | This year |
| `{history}` | Alone on its line: one line per commit, written with `history` |

The project root is the folder of the nearest `vfl.toml` (or the repository root without
one), so `{project}` is the repository name in most projects; set `project` to write
another name.

### The history

`history` writes each line of `{history}`, a `--` comment with these fields:

| Field | Value |
|-------|-------|
| `{date}` | The commit date, in `date_format` |
| `{author}` | The author of the commit |
| `{email}` | Their email |
| `{subject}` | The first line of the commit message |
| `{hash}` | The abbreviated commit hash |

`history_order = "newest"` (the default) lists the latest commit first, `"oldest"` the first
commit first. `history_limit = N` keeps the latest N commits (0: all). With

```toml
history = "--   {date}  {author}: {subject}"
history_order = "oldest"
history_limit = 2
```

the history of the example above is:

```vhdl
-- History         :
--   30/06/2026  Bob Martin: Add parity
--   01/12/2026  Bob Martin: Add file header
```

The history lists commits, so the commit being made is not in it yet: run `vfl header`
after committing, or let the history stop at the previous commit.

### Dates

`date_format` is a `strftime` format, for every date: the fields and the history. The
default is `"%Y-%m-%d"`.

| Format | Gives |
|--------|-------|
| `"%Y-%m-%d"` | `2026-06-30` |
| `"%d/%m/%Y"` | `30/06/2026` |
| `"%d %b %Y"` | `30 Jun 2026` |
| `"%B %e, %Y"` | `June 30, 2026` |
| `"%Y-%m-%d %H:%M"` | `2026-06-30 09:00` |

Commit dates are formatted by git, which knows every specifier; today's date (`{date}`,
`{year}`, and the dates of a file without commits) knows `%Y %y %m %d %e %H %M %S %b %B %j
%%`. When `date_format` changes, every date of the header is written again in the new
format.

### Verilog and SystemVerilog

One template serves both languages: in a Verilog or SystemVerilog file every leading `--`
becomes `//`.

```verilog
// ---------------------------------------------------------------------------
// Project         : Example SoC
// File            : counter.v
// Original author : Ada Lovelace <ada@example.com>
...
```

## Updating a header

A file without a header gets one, with a blank line after it; comments already at the top
that the template does not know stay under it. A file with a header gets it brought up to
date in place, on the lines from the top that are comments:

- the lines with fields and the history are written again;
- the lines without fields (`-- Description :` above) are kept as written, with the text
  after them and the lines under them that the template does not know, such as a
  description on several lines;
- missing lines of the template are added at their place;
- `vfl-ignore-file` comments are kept wherever they are.

Lines are recognized by the text before their first field, spaces aside, so the alignment
of the template can change. Renaming a label (`-- Author :` to `-- Original author :`)
makes a new line: delete the old one once.

In a file git does not know yet, `{author}` and `{email}` keep the value the header has,
until the first commit. `{created}` is never the day the header was inserted: it is the
first commit, or the file's creation date on disk.

## Lint waivers in the header

With [`[lint]` `ignore_file_zone`](configuration.md#lint) matching a line of the template
(`-- Lint waivers :` above), the editor's **Ignore in this file** quick fix writes its
`vfl-ignore-file` comments under it, and updating the header keeps them there.

## On save

With `update_on_save = true`, the header is brought up to date each time the file is saved,
before formatting on save:

- VS Code, and any LSP client that sends `textDocument/willSaveWaitUntil` (Neovim);
- Notepad++;
- Zed does not ask before saving: run the action with the formatter instead, with
  `"code_actions_on_format": { "source.vfl.header": true }` in its settings.

Git runs once per save (a few short processes, started together).

## The command

```sh
vfl header [--check] [--replace [FILE]] [PATHS]...
```

Without paths, every source file of the project from the current folder down; with paths,
those files and folders. `--check` rewrites nothing, lists the files whose header would
change and fails if there are any, for CI or a pre-commit hook. Several files are read from
git at once.

`--replace` removes old headers that do not follow the template (the comments at the top
of a file when no line of the template is there), instead of keeping them under the new
header. They are not lost: each is appended to `FILE` (default `vfl-old-headers.txt` in
the current folder) under a `==> path <==` line, before the file is rewritten.
`vfl-ignore` comments stay in the file. A header of the template is never removed, so run
it again any time.

```sh
vfl header                 # every file of the project
vfl header rtl/uart_tx.vhd # one file
vfl header --check         # CI: fail when a header is out of date
vfl header --replace       # old headers out, saved in vfl-old-headers.txt
```

## Editor settings

Every `[header]` key can also be set from the editor, over `vfl.toml` (see
[editor settings](editors.md)): VS Code `vfl.config` (`{ "header": { "project": "Example
SoC" } }`) or `vfl.configFile`, Notepad++ **My settings file (over vfl.toml)**, Zed
`lsp.vfl.initialization_options`.

## When git fails

Out of a git repository, or without git, the dates are today, the names are empty and the
history is empty. In a git repository, a git error is shown instead of a header with
wrong fields, with git's message, for example:

- `git cannot read the history of uart_tx.vhd: fatal: detected dubious ownership in
  repository`: the repository belongs to another Windows user (a network drive, a copy
  from another machine). Run the command git gives,
  `git config --global --add safe.directory <path>`.
- `cannot run git`: git is not on the `PATH` of the editor. Install Git for Windows with
  the option that adds it to the `PATH`, then restart the editor.
