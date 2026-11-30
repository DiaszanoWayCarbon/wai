# Pet proactivity: it keeps track of the owner's commitments and reminds them

Roadmap step 4 of the Bichinho (memory: bichinho-roadmap), project 3 of 3. Asked for on 2026-11-30.
Builds on project 1 (`2026-11-30-pet-assistant-persona-design.md`, the role) and project 2
(`2026-11-30-pet-memory-design.md`, the memories, the card section pattern and the MCP tools served
by the pet).

## Why

The owner finds the pet too passive. What they want it to do on its own, in their words: check
whether something is pending, look in Teams for something they arranged with someone and remind
them, and remind them when they committed to do something and it was not done.

## Goals

- **Rounds:** the pet looks on its own, first when the owner starts the day in wai, then every 2 h
  while they are active.
- **Commitments from Teams:** what the owner promised or arranged in a Teams chat or channel ("te
  mando amanhã", "fica comigo", "marquei com o Bruno"): what, with whom, due date when there is one,
  and the link to the message.
- **Done needs evidence and the owner's yes (owner's rule):** for each open commitment the round
  looks for evidence it was done (the owner's later message sending the thing, a PR). With evidence,
  the pet asks "parece que X está feito (evidência). É isso mesmo?" and marks it done only when the
  owner says yes.
- **Reminders:** a sticky bubble, whatever the Chaos stat, when a commitment is due today or late;
  clicking it opens the Teams message. After the day's first round, one summary bubble: open
  commitments, how many are due today or late, sessions waiting for the owner and PRs that need
  them (the last two the pet already knows without AI).
- **A "Pendências" section in the pet's card** (owner's choice, a sketch below) and the `@` chat:
  `@Bolota o que tenho pendente?` answers from the same list, and the owner can answer "é isso
  mesmo?" either way.
- **The house keeps the commitments** across pets, like the memories and the diary.
- **The README says plainly** that the pet reads the owner's Teams through their claude.ai
  Microsoft 365 connector, read-only, what it stores and what it costs.

```
Pendências
● Parece feito: mandar planilha — Ana — "segue a planilha" (ontem)  [Sim, feito] [Ainda não]
● Mandar planilha de emissões    — Ana   — hoje                      [Feito] [Não é]
● Revisar PR do inventário       — Bruno — sex                       [Feito] [Não é]
```

## Non-goals

- Doing things on its own: roadmap step 5, with the owner's permission.
- Requests others made to the owner that the owner did not answer.
- Email, calendar and SharePoint: the owner asked for Teams.
- Jira as evidence: the Atlassian connector is not logged in on the owner's claude.ai. Once it is,
  adding its read tools to the round is a small follow-up.
- Using the memories (project 2) in the round.

## Anti-goals

- It never marks a commitment done, or drops one, without the owner's yes.
- It never writes anywhere: the round may call only the Microsoft 365 connector's Teams read
  tools; everything else is denied without a prompt.
- It never stores message bodies: only a short line of what, the person's name, the due date and
  the link. Never secrets, tokens or passwords it reads.
- It never nags: at most one reminder bubble per commitment per day.
- A round never costs more than its cap, and never blocks the pet or its chat.

## Approaches

- **The pet runs `claude -p` with the Microsoft 365 connector (chosen by the owner, A).** The same
  background call the persona lines and the digest use, on Sonnet 5.5, with the connector's Teams
  read tools allowed by name and `--permission-prompts none`, so anything else is refused and
  nothing waits on a prompt. Lets the pet pick the model and cap the cost.
  - Proven on 2026-11-30: `claude -p --tools "" --allowedTools mcp__claude_ai_Microsoft_365__get_me
    --permission-prompts none` called the connector with no prompt.
  - Measured on the owner's machine: each request carries about 197k tokens of context (their
    plugins, hooks, skills and connectors), about $0.005 on Haiku; on Sonnet a round of about 10
    steps is estimated at $0.30. `--safe-mode` and `--setting-sources ''` cut that to about 4k
    tokens but also drop the claude.ai connectors.
- **The round runs in a wai background session, like the `@` chat (B):** rejected. It uses the
  default agent's model with no way to choose, may stop on a permission prompt with nobody there,
  and competes with the chat.
- **The pet talks to Microsoft Graph itself (C):** rejected. It needs an app registered in the
  company's Microsoft tenant, which depends on IT.

## How it works

- **When a round runs:** the pet is awake, no round is running, and either the local date changed
  since the last round or 2 h passed since the last one started. At most 5 a day. After a failure,
  the 30 min backoff the persona lines already use.
  - "Awake" is the pet's existing rule: an event (card click, session state, turn ended, session
    focus) in the last 20 min. An agent working at night can wake it and start the day's first
    round with nobody there; the cost is capped and the bubbles are sticky, so the owner still sees
    them in the morning.
  - Every round that starts counts toward the 5, failed or not, so the day's cost stays bounded.
  - A round that fails or hits its budget returns nothing usable: the window does not advance, and
    it never reaches back more than 7 days.
- **The call:** `claude -p` on `claude-sonnet-5-5`, without `--safe-mode` (it drops the connectors),
  `--tools ""`, `--allowedTools` with only the connector's Teams read tools and `get_me`,
  `--permission-prompts none`, `--no-session-persistence`, JSON output checked against a schema,
  `--max-budget-usd 0.50`, run from the pet's data folder so no project's `CLAUDE.md` loads.
  - The flags were proven on the owner's installed `claude` (2.1.x) with `get_me`; the plan's first
    task runs the whole flag set once (schema and budget included) against a real Teams tool before
    anything builds on it.
  - A call that fails (an older `claude` without a flag, a timeout) is a failed round like any
    other: backoff and a line on the pet's stderr, as the persona lines do today.
  - The tool names are hard-coded (`mcp__claude_ai_Microsoft_365__teams_list_chats`, and so on). A
    disconnected connector and a renamed tool look the same to the pet, so the "não consigo ver o
    Teams" line says to check the Microsoft 365 connector in claude.ai, which covers both.
- **What the round gets:** the owner's local date, time and time zone; the window to read (7 days
  back on the very first round, then from the last successful round's start); the open
  commitments with their ids; the links of evidence the owner already turned down; the PRs the pet
  knows, as possible evidence. Those PRs are what the pet already gets from wai-waycarbon's
  `prs.mine` (link and state of the owner's open PRs); there is no new fetch, and a merged PR is not
  known. The Teams messages are the main evidence.
- **What it returns:** new commitments (what in Brazilian Portuguese, who, due date or none, link,
  when it was said); evidence for open ones (id, a short line, link); and whether Teams was
  reachable. Evidence that a commitment is no longer needed ("não precisa mais") counts too, with
  the same question.
- **What the pet does with it:** a new commitment whose link is already known (open, done or
  dropped) is ignored; unknown ids are ignored; evidence whose link the owner already turned down
  is ignored. Evidence moves a commitment to "asking" and queues the question bubble.
- **A commitment:** id, what, who, due (optional), link, when it was said, state (open, asking,
  done, dropped), the evidence while asking, the evidence links turned down, and the last day it
  was reminded. Done and dropped ones stay 30 days so a round does not add them again, then go.
  - Its identity is the Teams message's link; when the connector gives no link, the message id; a
    commitment with neither is dropped. The bubble opens the link the way PR links open today, with
    the system's default handler (the Teams app or the browser).
- **Answers:** "Sim, feito" marks it done; "Ainda não" sends it back to open and remembers that
  evidence's link; "Feito" marks an open one done; "Não é" drops it.
- **Reminders:** the question bubbles and the due bubbles are sticky, priority 3 like the PR
  bubbles, and not chatter, so the Chaos gap does not hold them. At most 3 reminder bubbles per
  round; the rest wait in the section. Commitments without a due date only appear in the summary
  and the section.
- **Teams not reachable** (the connector is disconnected or not logged in): the round says so in
  its result, and the pet says once a day "não consigo ver o Teams: conecte o Microsoft 365 no
  claude.ai".
- **Tools on the `bichinho` MCP server, served by the pet:** `list_commitments` (open and asking,
  with ids and evidence) and `resolve_commitment(id, answer)` with the four answers above. The
  brief tells the agent to list before answering about pending things, and to resolve only on the
  owner's word. The chat agent judges whether the owner's reply is a yes; when it asks, it names
  the commitment, and when a reply could fit more than one, it asks which. The pet adds no guard
  of its own.
- Every change to the commitments (round result, tool call, the section's buttons) goes through
  the pet's single serve loop, as in project 2.

## Calls made without the owner (check these)

- At most 5 rounds a day, $0.50 cap each (estimated $0.30), so at most $2.50 a day.
- First round reads 7 days back; later rounds read from the last successful round.
- Only the Teams read tools are allowed; email, calendar and SharePoint stay out.
- Jira becomes a follow-up after the owner logs in the Atlassian connector, not part of this
  version (I had said it would come in once logged in).
- "No longer needed" is evidence too, with the same question.
- One reminder per commitment per day; at most 3 reminder bubbles per round; no-due-date
  commitments only in the summary and the section.
- "Ainda não" never asks again about the same evidence.
- Done and dropped commitments are kept 30 days to avoid adding them again.
- The card has collapsible sections, not tabs: "Pendências" (and project 2's "Memórias") are
  sections.
- Only the extension changes: wai-bichinho 0.11.0, after 0.9.0 and 0.10.0; extension API stays 1.15.
  Its plan is written after 0.10.0 is merged, since it reuses project 2's card section and tools.
- Every round that starts counts toward the 5; a failed or cut-off round does not advance the window.
- An agent working at night can start the day's first round; accepted (capped, bubbles sticky).
- Tool names hard-coded; one "check the connector" line for both disconnected and renamed.
- PR evidence is only what `prs.mine` already sends (open PRs); no new fetch.
- A commitment's identity: the message link, else the message id, else it is dropped.
- The chat agent judges the owner's yes; no extra guard in the pet.

## Left to the builder

- Trimming the round's context (flags that keep the claude.ai connectors but drop the owner's
  plugins, hooks and skills), its effort level and timeout, measured against the $0.50 cap.
- The exact list of allowed tool names.
- The prompt's wording and the schema's shape.
- The section's layout, following the card's existing sections and tables.
- The file layout of the commitments.
