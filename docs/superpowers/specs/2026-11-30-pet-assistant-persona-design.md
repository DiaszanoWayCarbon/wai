# Pet assistant persona: stats that shape how it talks

Roadmap step 4 of the Bichinho (memory: bichinho-roadmap), project 1 of 3. Asked for on 2026-11-30.

## Why

The owner: the Bichinho is becoming a personal assistant, not a Tamagotchi. Feeding and petting
"don't serve anything", and the stats barely change anything today: they are rolled at hatch and
only flavour the bubble's pooled lines through `persona()` (a phrase at 7 or more, or 3 or less;
nothing in between). The `@` chat brief never sees them. The owner wants the AI agent to get the
roll and "play that role, a role that changes with the creature it is".

## Goals

- **Care goes:** feeding, petting, hunger, love, the `hungry` and `sad` moods, their lines
  (`feed`, `pet`, `hungry`, `lonely`), their diary notes, the card and ⋯ menu actions, and the Love
  bar. An existing `pet.json` still loads; `fed_at`, `love` and `loved_at` are ignored.
- **One role text** built from the creature (its nature, rarity pride, shiny vanity, as today) and
  the four stats as numbers 1–10, each with what its two ends mean; the model interprets the values
  between. It feeds both the pooled lines' prompt and the `@` chat brief.
- **The stats** (the owner's meanings; splitting Focus from Chaos is my call, so they don't overlap):
  - **Focus**, what it talks about and how long. High: only work, short, only what is needed.
    Low: chats and drifts.
  - **Calm**, its tone when things go wrong. High: calm. Low: dramatic.
  - **Chaos**, how much it talks. High: comments on everything, all the time. Low: speaks when
    something happens. Chaos is also applied in code: the idle chatter gap goes from 30 min at
    Chaos 1 to 3 min at Chaos 10 (today a fixed 15 min).
  - **Charm**, how kind it is. High: gentle. Low: grumpy, never offensive.
- **No baby talk:** from level 1 it talks as an assistant. Levels, forms and eggs stay.
- **Model (owner's choice):** the pooled lines run on Haiku 5.5 (`claude-haiku-5-5`) instead of
  Opus 5.5, about 1/40 of the price; move up a model only if the lines get worse.

## Non-goals

- Changing the stats: the owner chose rolled at hatch, then fixed. Drifting with how the owner
  reacts may come with project 2.
- The memory bank (project 2) and acting unprompted (project 3).
- How much it acts on its own. That will be the owner's permission, never a rolled stat (project 3).

## Anti-goals

- The role changes tone and length, never content or correctness. A calm pet still says the CI broke,
  a grumpy one still answers right, and a chaotic one never floods the user's sessions.

## Approaches

- **Numbers with both ends, the model interprets (chosen).** Matches "pass it to the agent to
  interpret"; less Go than today.
- **Keep thresholds in Go:** rejected. A stat between 4 and 6 says nothing, against the owner's ask.
- **The agent decides when to speak:** rejected for now. It costs an AI call per idle line and
  belongs to project 3.

## Calls made without the owner (check these)

- The Focus/Chaos split above.
- Chatter gap range: 30 min (Chaos 1) to 3 min (Chaos 10).
- Pools written before this version are treated as stale and rewritten, so the old care lines and
  baby talk go away right after the update instead of within 6 hours.
- Only the extension changes: wai-bichinho 0.9.0, extension API stays 1.15.

## Left to the builder

- The role text's English wording and how the two ends are phrased.
- How the gap is interpolated between Chaos 1 and 10.
- README: drop the Care paragraph and the frozen-hunger note; describe what the stats do.
