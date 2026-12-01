# Familiar: rename, the assistant's tab, and hidden sessions

## Intent

The Bichinho stopped being a pet: it answers @messages, fixes PRs, keeps commitments and learns how
the owner works. The owner wants it to feel like an assistant that works out of sight:

- it carries a name that fits the new concept;
- its tab shows the work first, and the creature second;
- the owner decides when one of its sessions appears.

On 2026-12-01 the owner gave it a task. It opened a session that showed up in the sidebar. The
owner's words: "eu quero escolher quando o painel da conversa com o Familiar vai aparecer, quando
eu solicitar para ele mostrar ai sim ele mostra na barra lateral, caso contrário ela fica hidden."

## Goals

- **Rename.** The extension is called **Familiar**, with id `wai-familiar`. The owner keeps the
  pet, its memories and its history across the rename.
- **Hidden sessions.** Every session the Familiar opens is hidden: its own chat, the sessions it
  delegates to and its PR fixes. A hidden session is not in the sidebar. It appears there, and in
  a pane, only when the owner asks to see it: by telling the Familiar, by clicking its bubble, or
  with "Show session" in its tab.
- **The new tab (option A of the mockup).** It has a header, an ask box and three segmented tabs:
  Now, Memory and Creature.
- **One release.** 0.12.1 (sessions stay in the background, answers are paged in the bubble), the
  rename and the new tab ship together as wai-familiar 0.13.0. The wai change ships in a wai
  release before that.

## Non-goals

- No new panel node types. The tab uses only what API 1.15 already draws.
- History is not touched. Past sessions stay listed wherever the agent keeps them.
- No hiding for sessions the user opens themselves.

## Anti-goals

- A task the owner gives the Familiar shows up in the sidebar or takes a pane before they ask.
- A hidden session waits on a permission or a question and nobody tells the owner.
- Hidden sessions pile up for good: still running, reopened on every launch, and with no way for
  the owner to close them.
- The rename loses the pet, its memories or its commitments.

## Constraints

- wai is Rust/gpui. Extensions talk JSON-RPC over stdio. The Familiar is Go.
- Today the API is 1.15 (`crates/wai-ext/src/manifest.rs:98`, the same on origin/development).
  This work makes it **1.16**. Check origin's number again before bumping: another branch may
  bump it first.
- The repo's release rules (`CLAUDE.md`):
  - every push to `main` releases wai, with the version taken from the `feat:`/`fix:` commits;
  - extensions ship on their own `<id>-v<version>` tags and are committed as `chore:`;
  - no scope in commit types, no Co-Authored-By;
  - publish only after the owner's explicit yes.
- Extension updates are matched by id (`page::listed_update`). A new id is a new extension, so
  installing wai-bichinho never brings wai-familiar.
- Extension data lives in `<config>/extension-data/<id>` and survives updates and uninstalls
  (`crates/wai-ext/src/store.rs:19`).
- Open sessions are saved in `state.json` and reopened on launch (`Workspace::restore`). The fix
  flow relies on this: a fix session opened before a restart is still listed after it
  (`fix.go`, `fixSince == 0`).

## Approaches (for hiding)

1. **Chosen: `background: true` now means hidden** (API 1.16). A session opened in the background
   stays hidden until `sessions/show`. Only the Familiar uses `background` today, so no other
   extension breaks, and the installed 0.12.0 benefits from the new wai too. It is the smaller
   change.
2. A new `hidden` flag beside `background`. Rejected: one more option in the API that no extension
   needs apart from this one.

The owner chose 1 on 2026-12-01.

## Design

### 1. wai: hidden sessions (API 1.16)

**Marking and showing.**

- A session an extension opens with `background: true` is **hidden**.
- `sessions/show` on a hidden session clears the flag for good and shows it in a pane, as it does
  today.
- When the user opens a session themselves, it is never hidden.

**Where hidden sessions do not appear.** Hidden sessions are left out of every place the user
sees or reaches open sessions:

- the sidebar's Open list and its groups;
- the "needs you" count;
- the Agents view;
- any keyboard or palette switching between sessions.

The builder greps every user-facing reader of `Workspace::sessions`.

**Notifications.** A hidden session sends no system notification: the Familiar's bubble tells the
owner.

**Extension-facing calls.** These still see hidden sessions:

- `sessions/list`, `sessions/read`, `sessions/prompt`, `sessions/cancel`;
- session events.

`sessions/list` adds `"hidden": true|false` to each row.

**Restarts.** The flag is saved with the open session in `state.json`, together with the id of
the extension that opened it (its *opener*). A restored session comes back still hidden. This
keeps the fix flow working across a restart.

**Orphans** (*my call*). A hidden session whose opener is not installed and enabled has nobody
who can show or close it, so wai unhides it into the sidebar, where the user closes it. This
happens:

- when its opener is uninstalled or disabled;
- at restore, when its opener is not installed and enabled.

This also covers the move from Bichinho to Familiar: once Bichinho is removed, its sessions come
back into view. A crashed extension is restarted by the host, so its sessions stay hidden.

**New method: `sessions/close {agent, session}`.** It is covered by the `sessions:control`
permission. It is *my call*: it is the only way the Familiar can clean up sessions the owner
cannot see (see the anti-goals). It answers with an error, and closes nothing, unless all three
hold:

- the calling extension is the session's opener;
- the session is still hidden;
- its turn is not running (an extension gets no confirm dialog).

Otherwise it ends the session as `end_session` does: the session leaves `state.json`, and the
agent's own history keeps it.

**Docs.** `docs/extensions.md` documents API 1.16: the new meaning of `background`, the `hidden`
field in `sessions/list`, and `sessions/close`.

### 2. Familiar: the rename

**Identity.**

| What | Today | After the rename |
|---|---|---|
| id | `wai-bichinho` | `wai-familiar` |
| display name | Bichinho | `Familiar` |
| folder | `extensions/wai-bichinho/` | `extensions/wai-familiar/` |
| binary | `wai-bichinho` | `bin/wai-familiar` |
| MCP server | `bichinho` | `familiar` |
| panel titles | Pet, Pet card | `Familiar` (dock), `Familiar` (sidebar tab) |
| icon | paw-print | kept |

The manifest declares `api = "1.16"`.

**Migration.** On its first run, when `extension-data/wai-familiar/pet.json` is missing and
`extension-data/wai-bichinho/pet.json` exists, the Familiar copies the old file. It copies and
never moves, so the old data stays as a fallback.

**Text.**

- The brief and the tool names in the brief say `familiar`.
- The persona text that calls it a pet or bichinho is rewritten as the owner's familiar/assistant.
- The creature (its form, such as Smaug the Dragão) stays: it is the Familiar's body.

**Index.**

- `extensions/index.toml` drops the `wai-bichinho` entry and adds `wai-familiar` 0.13.0.
- The README says how to move over: install Familiar, then remove Bichinho. The data follows.
- *My call*: no automatic swap. The owner is the only user, and a by-id update cannot rename.

**Version.** 0.13.0, on tags `wai-familiar-v0.13.0`. Old `wai-bichinho-v*` tags stay.

### 3. Familiar: its sessions

**Tracking.**

- The Familiar records every session it opens: its chat, its fixes, and those opened through the
  `open_session` tool. It takes the ids from the `sessions/open` replies, including bridged ones.
- These ids are saved in `pet.json`.

**Waiting on the owner.** A permission or question event from any recorded session raises a "needs
you" bubble, the way `chatNeeds` does today for the chat only. A click shows that session.

**Closing.**

- A delegated or fix session is closed with `sessions/close` once three things hold:
  - its turn ended;
  - the Familiar has reported the result in the bubble;
  - it is still hidden.
- Its own chat session is kept and reused, as today.
- The LLM gets a `close_session` tool for the sessions it opened.
- *My call*: closing waits for the report, so nothing the owner has not heard is thrown away. A
  session the owner has shown is theirs, and the Familiar never closes it.
- A cap (*my call*), for sessions that never report, such as after a missed turn end: the Familiar
  keeps at most 5 idle hidden sessions besides its chat. When it opens another, it closes the
  oldest idle one. A session waiting on the owner is not idle and is never closed this way.

**Brief (0.12.1 wording, kept).** The Familiar's sessions stay in the background, and it talks to
the owner only through its bubble. It calls `show_session` only when the owner asks to see a
session.

### 4. Familiar: the tab (mockup option A)

The approved mockup is `.superpowers/brainstorm/*/content/familiar-card.html` in this worktree.
The tab has these parts, top to bottom:

**Header.**

- The sprite at scale 2, the name and a rarity badge.
- "<form> · Lv N" and "final form" when it applies.
- An XP bar with "x / y XP to Lv N+1".
- A status line:
  - "Working · <what>" while a recorded session runs;
  - "Asleep since HH:MM" while asleep;
  - otherwise idle.

**Ask box.** An input, "Ask <name>…", whose submit sends the text as an @message.

**Segmented tabs.** Now (with the needs-you count), Memory (with the count), Creature.

**Now.**

- **Needs you.** One row per item, with buttons:
  - a red CI on an owner PR: Fix (primary) and Open;
  - a due commitment: Done, Not it and Open (Teams);
  - a hidden session waiting on a permission or question: Show.
- **Working on.** A spinner and the title for each running recorded session, with Show session.
- **Last answer.** The question and the full answer in markdown, with Open session (it shows the
  chat session).
- **Footer.** "Today · Teams rounds a/b · fixes c/d · digests e/f".
- **Empty or asleep.** A short line and no boxes.

**Memory.**

- A "Remember something…" input.
- A "Pinned · in every chat" group, then "Learned N".
- Each row has a ⋯ menu: Pin/Unpin and Forget.

**Creature.**

- An evolution strip: form → level → next form, with ✓ for reached forms.
- Personality pips with one plain hint each.
- Rename (an input and a button).
- Eggs, with Hatch.
- Collection and Past familiars, both collapsed.

The tab is built from the API 1.15 nodes: `tabs`, `input`, `table`, `progress`, `pixels`,
`section`, `list`, `card`, `kv`, `alert`, `spinner`, `button`, `menu` and `column`. It replaces
`cardTree` in `main.go`.

## Release

1. **wai**, as a `feat:` commit: hidden sessions and API 1.16. Merge into `development`,
   fast-forward `main` and push. CI releases wai.
2. **wai-familiar 0.13.0**, as `chore:` commits: tag, build, then list it in the index. This step
   needs the owner's yes, and wai with 1.16 out first.

The feature branch `feat/pet-assistant` holds 0.12.1 (8bdddd6) and is not merged into
`development` yet. The builder merges `development` into it first.

## Left to the builder

- How to store the hidden flag: a field on `ChatSession` or a set on `Workspace`.
- The exact strings of the Familiar's empty and asleep lines.
- Splitting `main.go`'s card code into its own file if it grows (for example `card.go`).
- Test names. Each behavior above gets a test in the crate or package that owns it: wai's
  `TestAppContext` tests and the Go package tests.
