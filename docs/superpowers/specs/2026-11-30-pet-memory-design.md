# Pet memory: it learns how the owner works

Roadmap step 4 of the Bichinho (memory: bichinho-roadmap), project 2 of 3. Asked for on 2026-11-30.
Builds on project 1 (`2026-11-30-pet-assistant-persona-design.md`); project 3 (acting unprompted)
will read these memories to know what to suggest.

## Why

The owner finds the pet too passive: "it needs to learn how I work and how I do things, suggest
things and even do them itself". The owner's own idea: a memory bank that the pet, when idle,
reviews to drop what is little used, with some memories kept for good until the owner says
otherwise.

## Goals

- **Two sources (owner's choice C).**
  - **It observes:** while it sleeps (already: 20 min without an event), it reads what changed in
    the owner's sessions since the last time, and turns it into memories ("creates branches from
    `development`", "opens PRs as drafts", "works on wai and the waycarbon repos"). A memory that
    already exists is reinforced instead of repeated.
  - **It is taught:** `@Bolota lembra que …` adds a memory; `@Bolota lembra pra sempre que …` adds
    a pinned one; `@Bolota esquece …` removes one (pinned too, since the owner asked);
    `@Bolota o que você sabe de mim?` answers from them.
- **Use is counted:** a memory is used when the pet looks it up to answer, and later (project 3) to
  suggest or act.
- **Cleanup while it sleeps:** unpinned memories go when little used; pinned ones only by the
  owner's order.
- **A "Memórias" section in the pet's card (the card has collapsible sections, not tabs)** (owner's choice): the list, pinned first then the most
  used, each with pin/unpin and delete.
- **The house keeps them:** memories belong to the owner, not to a pet, like the diary today.
  Hatching or switching pets keeps them.
- **The README says plainly** that the pet reads the owner's sessions to learn, what goes to Claude
  and where the memories live.

## Non-goals

- Acting or suggesting on its own (project 3).
- Stats drifting with how the owner reacts (left open by project 1; not asked for).
- A switch to stop it observing. The owner chose C; add one if they ask.
- Sharing or syncing memories across machines.

## Anti-goals

- It never stores secrets, tokens, passwords, emails or other personal data it sees in a session,
  even when the owner pasted them.
- It never forgets a pinned memory by itself.
- Learning never costs more than the caps below, and never blocks the pet or its chat.

## Approaches

- **The pet stores and digests (chosen by the owner, A).** Memories live in a file in the pet's
  data folder. The digest uses the same `claude -p` call the persona lines use (`--safe-mode`, no
  tools, no saved session, `--max-budget-usd 0.10`), but on Sonnet 5.5 (`claude-sonnet-5-5`, owner's
  choice: it must judge what is a habit and what is a secret, which Haiku may get wrong). The `@` agent reaches them through new tools on
  the pet's MCP server from 0.8.0. The pet counts use exactly, because it answers the lookups.
- **The digest runs in the pet's chat session (B):** rejected. It would occupy the chat while it
  sleeps, cost more, run slower, and may stop on a permission prompt with nobody there.
- **Claude Code's own auto-memory (C):** rejected. It is tied to Claude Code and to one project
  folder, and the pet could neither count use, clean up nor list the memories.

## How it works

- **A memory:** its text (Brazilian Portuguese, one short sentence, as the owner reads it in the
  section), whether it is pinned, where it came from (`observed` or `taught`), when it was created,
  how many times it was used and reinforced, and when it was last touched (used, reinforced or
  created).
- **The digest (on falling asleep):**
  - Runs only when some session changed since the last digest, at most once per sleep, at most
    6 times a day (so at most $0.60 a day), with the 30 min backoff after a failure the persona
    lines already use.
  - Input: what changed per session since the last digest, read with `sessions/read`, favouring
    what shows how the owner works: the owner's messages, the permissions they answered and how,
    the questions they answered. The agents' replies are cut down. The input has a size cap.
    The pet's own chat session is included: that is where it gets taught.
  - "Changed" is tracked per session: the pet keeps each session's transcript length at the last
    digest (`event/session_update` and `sessions/read` give `total`) and reads only past it. A
    session closed before the pet sleeps is not digested; a transcript shorter than its cursor is
    read from the start.
  - From the pet's own chat session it takes only the owner's messages.
  - It also gets the current memories with their ids, and returns the memories to add and the ids
    to reinforce. Schema-checked JSON, like the persona pools. Unknown ids are ignored, and an add
    whose text matches an existing memory (case and spaces aside) reinforces it instead, so a fact
    taught with `remember` and seen again in the chat is not stored twice.
  - Every new sleep may digest; the 6-a-day cap is what limits it.
  - It adds a diary note ("dreamt about the day") so the persona lines can mention it.
- **The tools (on the `bichinho` MCP server, served by the pet itself, not by wai):**
  - `recall(query)`: the memories that best match, at most 10; each one returned counts as a use.
  - `remember(text, pinned)`: adds a taught memory.
  - `forget(id)`: removes it, pinned or not. The brief tells the agent to call it only when the
    owner asks.
  - `list_memories`: all of them, for "o que você sabe de mim?"; this does not count as use.
- **The brief:** carries the pinned memories, and tells the agent to `recall` before answering
  anything about how the owner works.
- **Cleanup (after the digest, in the same sleep):** unpinned memories untouched for 60 days go;
  then, if more than 200 unpinned remain, the lowest scored (uses plus reinforcements, oldest touch
  first) go until 200 remain.

## Calls made without the owner (check these)

- At most 6 digests a day, each capped at $0.10.
- The thresholds: 60 days untouched, 200 unpinned memories.
- Memories in Brazilian Portuguese; everything else in code and docs stays English.
- Use is counted only when `recall` returns a memory; listing them does not count, and pinned
  memories in the brief do not count.
- Only the extension changes: wai-bichinho 0.10.0, after project 1's 0.9.0; extension API stays 1.15.
- Sessions closed before the pet sleeps are not digested (no buffering of updates).
- Every change to the memories (digest result, tool calls, the section's buttons) goes through the
  pet's single serve loop, as the persona results and `bridged` calls already do; nothing writes
  them from another goroutine.

## Left to the builder

- How `recall` matches (plain word overlap over 200 short sentences is enough).
- The input's size cap and how agent replies are cut.
- The file layout (a field in `pet.json` like the diary, or its own file).
- The section's exact layout, following the card's existing sections and tables.
- The digest prompt's wording, including the never-store-secrets rule.
