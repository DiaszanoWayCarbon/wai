# Pet acts: it fixes the owner's PRs that need attention, with their yes

Roadmap step 5 of the Bichinho (memory: bichinho-roadmap). Asked for on 2026-11-30. The owner was
away when this was written: they asked for it to be specified with my own calls and queued after
step 4's three projects, built but **not published until they review this document**. Every call
below is mine unless marked as the owner's.

## Why

The owner finds a pet that only reacts useless; they want it to act on the PRs that need
attention: open a wai session on its own, fix the PR, report what it did, and ask permission for
critical actions such as deploys or removing features (the owner's words, roadmap of 2026-11-23).

## Goals

- **It offers.** When one of the owner's PRs needs attention (`conflict`, `ci_failed`,
  `changes_requested`, as the pet already knows from wai-waycarbon's `prs.mine`), the existing
  `pr_fix` bubble also offers to fix it ("… quer que eu corrija? Me chame no cartão ou com
  @<nome>").
- **It acts only on the owner's yes, every time.** A "Corrigir" button in a new "Correções" section
  of the card, or `@<nome> corrige o PR …` in the chat (through a new `fix_pr` tool on the pet's
  MCP server, which the brief tells the agent to call only when the owner asked for that PR).
- **It fixes in a wai session the owner can watch.** On the yes, the pet opens a background
  session (`sessions/open`, the owner's default agent, `send`) with a fix prompt. The session shows
  in the sidebar's open list like the `@` chat's.
- **It reports.** When the fix session's turn ends, the pet reads its last reply and says a sticky
  bubble ("Corrigi o PR repo#N: …" or "Não consegui corrigir o PR repo#N: …"); clicking it opens the
  PR. The section keeps the last report per PR with [Ver sessão], and the diary gets a note.
- **Critical actions wait for the owner.** The fix prompt forbids merging, deploying,
  force-pushing, deleting branches and removing features; when one of them seems needed, or the
  fix is unclear, the session stops and explains instead. Anything the agent's own permission rules
  ask about makes the session wait for the owner (`needs_you`), and the pet says the fix needs
  them.

```
Correções
● inventories#812 — CI falhou                       [Corrigir]
● wai#430         — corrigindo…                     [Ver sessão] [Cancelar]
● front#77        — corrigido: ajustei o teste do…  [Ver sessão]
```

## Non-goals

- Acting without a yes, even for small fixes. A setting for that may come once the owner trusts it.
- Acting on project 3's Teams commitments.
- PRs that are not the owner's (`prs.mine` only lists theirs), reviews of others' PRs, merging.
- Choosing the model: the session uses the owner's default agent, like the `@` chat.

## Anti-goals

- It never merges, deploys, force-pushes, deletes a branch or removes a feature.
- It never starts a fix without the owner's yes for that PR.
- It never runs two fix sessions at once, and never more than 3 a day.
- It never touches the owner's own sessions; it prompts only the sessions it opened.

## Approaches

- **A background wai session with the default agent (chosen).** Reuses `sessions/open`,
  `sessions/read`, `sessions/show`, `sessions/cancel` and `event/turn_ended`, which the pet already
  uses for the `@` chat; no wai change. The owner sees and can take over the session, and the
  agent's own permission prompts still apply.
- **The pet runs `claude -p` with edit tools itself:** rejected. The owner could not watch or take
  over, and nothing would ask before a risky command.
- **The `@` chat session does the fix:** rejected. It would keep the chat busy for the whole fix.

## How it works

- **The fix prompt** (English, the builder words it): the PR's link and why it needs attention;
  find the owner's local clone of the repository (clone it into a temporary folder if there is
  none), check the PR's branch out in a new git worktree, fix only what the reason asks for (the
  failing check, the conflict with the base branch, the review comments), run the repository's
  tests, commit following the repository's conventions and the owner's instructions, push to the
  PR's own branch, remove the worktree, and end with a short report in Brazilian Portuguese whose
  first line says what was done. Then the forbidden list above, and "when unsure, stop and
  explain".
- **A fix:** the PR's link, its reason when it started, the session (agent, id), the state
  (running, fixed, failed, cancelled), the report's first line, and when it started. The pet keeps
  the last fix per PR; the house keeps them across pets, like the diary.
- **The turn ending:** `end_turn` reads the session's last reply and marks the fix fixed, unless
  the first line says it could not or stopped (the prompt asks it to start with "Não consegui" or
  "Parei" then); any other reason marks it failed. The report bubble is sticky, priority 3, not
  chatter.
- **The session closed** while running: the fix is marked cancelled, without a bubble.
- **[Cancelar]** calls `sessions/cancel` and marks it cancelled.
- **Limits:** one fix at a time ("já estou corrigindo o PR …" otherwise), at most 3 started per local
  day. A PR may be fixed again after a fix ends; its row offers [Corrigir] again while it still
  needs attention.
- **The `needs_you` line** for the fix session names the PR, and clicking opens the session.
- Every change to the fixes goes through the pet's single serve loop, as the chat does.
- **What `prs.mine` gives:** only each PR's link and reason. The row shows `repo#N` cut from the
  link; the agent finds the branch itself with `gh`.
- **The fix session gets the pet's MCP server** (`own_sessions` gives it to every session the pet
  opens; there is no per-session choice). The limits live in the pet, not in the tool, so a fix
  agent calling `fix_pr` is refused like anyone else ("já estou corrigindo …"); the fix prompt also
  tells it not to use the `bichinho` tools. The pet's "own session" check covers the fix session
  too, so `show_session` and `cancel_session` work on it.
- **Only the first turn counts:** the fix ends on the first `turn_ended` after it started. If the
  owner takes over and sends more, those turns are theirs and produce no report. A permission
  prompt inside the turn does not end it.
- **Reasons:** `end_turn` and `max_tokens` read the report; `cancelled` marks it cancelled without
  a bubble; any other reason marks it failed with the "Não consegui" bubble.
- **A restart:** on start, a fix still marked running whose session is not in `sessions/list` is
  marked cancelled without a bubble, so it never blocks the one-at-a-time limit.
- **The daily count:** a fix counts once `sessions/open` succeeded; the day is the pet's local day.
- **Storage:** the fixes live in `pet.json`'s house state, next to the diary, not in the pet.

## Calls made without the owner (check these)

- All of it: the owner asked for my calls while away. The ones most worth checking:
- A yes before every fix, not only before critical actions.
- The forbidden list: merge, deploy, force-push, deleting branches, removing features.
- The session pushes the fix to the PR's own branch once the owner said yes, without asking again.
- At most 3 fixes a day, one at a time; uses the default agent's model.
- The agent finds the local clone itself and works in a new worktree (sessions/open has no folder).
- Only the extension changes: wai-bichinho 0.12.0, API stays 1.15. Built after 0.11.0 and kept on its
  branch, not released, until the owner reviews this document.

## Left to the builder

- The fix prompt's wording.
- The section's layout, following the card's existing sections and tables.
- How the report's first line is cut for the bubble and the section.
- The file layout of the fixes.
