# wai-bichinho

A small pet that walks in a dock at the foot of the sidebar. It hatches from an egg, grows with your agents' finished turns, reacts to the focused session, and talks like an assistant with a temperament rolled from its stats.

## Build and install

```sh
cd extensions/wai-bichinho
go build -o bin/wai-bichinho .
```

Then in wai: Extensions, install from folder, pick this folder, and review the consent (`process`, `panels`, `sessions:read`, `sessions:content`, `sessions:control`, `mentions`, `events:wai-waycarbon`). It needs a wai with extension API 1.13.

## Playing

- **The egg.** The first one is free: pick **Hatch** in the pet's ⋯ menu. You get another egg every 25 finished turns, up to 3. Hatching a new one moves the current pet to **Your pets**; nothing is ever deleted.
- **Rarity.** An egg is Common (60%), Uncommon (25%), Rare (10%), Epic (4%) or Legendary (1%), shown by the level badge's colour, and one in 40 is shiny (✦). Rarer pets roll higher stats.
- **Forms.** 25 lines and 40 forms, drawn in pixels: 7 common, 6 uncommon, 4 rare, 4 epic and 4 legendary lines. The card's **Collection** shows which forms you have hatched or evolved into.
- **Evolution.** Most lines evolve at Lv 5 and Lv 15 (three forms) or at Lv 10 (two forms); some never evolve. The card says when the next form comes.
- **Shiny.** One egg in 40 is shiny (✦) at any rarity, with its own colours.
- **Growing.** Each finished turn in any session gives 10 xp (2 for a cancelled one). Levels come at 25, 100, 225, 400… xp.
- **Your pets.** The card lists every stored pet with its form and level; **Use** (or **Switch pet** in the ⋯ menu) swaps it in and stores the current one.
- **Stats.** Four stats from 1 to 10, rolled when it hatches, set its temperament: **Focus** (only work and short, or chats and drifts), **Calm** (calm or dramatic when things go wrong), **Chaos** (how often it chats: a chatter line at most every 30 minutes at 1, down to every 3 minutes at 10) and **Charm** (gentle, or grumpy but never offensive). They change its tone and length, never what it reports.
- **Moods.** It works along with the focused session, shouts when any session needs you, frowns at an error, and falls asleep after 20 minutes without activity.
- **PRs.** With wai-waycarbon installed, it hears its `prs.mine` event: it flashes when one of your PRs is approved or needs a fix (conflict, failing CI, requested changes), then looks alert while any need a fix and happy while any wait to merge. A click on its PR bubble opens that PR; the bubble stays until you click it or the PR moves on (fixed, merged, closed), and steps aside for a session that needs you. Without wai-waycarbon it just never hears it.
- **Pending.** While you work, it reads your Teams for what you promised or arranged with someone ("te mando amanhã", "fica comigo"): once when your day starts in wai, then every 2 hours while you work, at most 5 times a day (see below). When it finds a later message or one of your PRs that looks like the thing done, it asks you before closing it ("Parece feito: … É isso mesmo?"); it never closes one on its own. It reminds you in a bubble of the ones due today or late, once a day each and at most 3 bubbles at a time, after a summary of the day (pending items, sessions waiting for you, PRs to fix). A click on a bubble opens the message (or, for a question, the evidence). The card's **Pending** lists them, the ones asking first, then by due date, with **Done** and **Not it** (or **Yes, done** and **Not yet**). Ask `@<name> o que tenho pendente?` too.
- **Memories.** It keeps how you work, in pt-BR sentences. Teach it with `@<name> lembra que …` (or `lembra pra sempre que …` to pin it), make it drop one with `@<name> esquece …`, and ask `@<name> o que você sabe de mim?`. It also learns while it sleeps (see below). An unpinned memory nobody used or confirmed in 60 days is forgotten, and above 200 unpinned the least used go first; pinned ones stay until you forget them. The card's **Memories** lists them, most used first, with **Pin** and **Forget**.
- **Talking.** It speaks in a small speech bubble with a tail, in Brazilian Portuguese. It speaks when it hatches, finds an egg, levels up, when a session needs you or hits an error, when a PR is approved or needs a fix, and now and then (as often as its Chaos allows) when a turn ends or it wakes up. The bubble waits while the mouse is over it, dims while the prompt box has text, and closes on a click. The `needs_you` line sticks until you deal with it and shrinks to a bouncing "!" after a few seconds.

## Talk to it

Type `@<name> <message>` in any prompt box (a pet called Bolota Jr answers to `@BolotaJr`). The bubble shows "…" while it thinks, then the answer's first sentence; a click closes it, or shows the pet's session when there is more to read. It asks for you in the bubble when its session needs a permission or an answer, and answers up to 5 waiting messages one at a time.

In its session it has wai tools (MCP server `bichinho`): it lists, reads, opens, prompts, shows and cancels sessions, knows your PRs from wai-waycarbon, keeps its memories with `recall`, `remember`, `forget` and `list_memories`, and your commitments with `list_commitments` and `resolve_commitment` (only on your word). For long work, such as fixing a PR, it opens a new session. It never answers another session's permissions or questions, and it cannot prompt or cancel its own. Only the pet's session gets these tools, never yours. They need a wai with extension API 1.15 and an agent that takes MCP servers, such as Claude Code or Codex.

**Agent and privacy.** What you send with `@` goes to your default agent, in a background session the pet opens and reuses; the session runs with your agent's rights and asks for permissions as your own sessions do. It also gets the pet's name, form, level and mood, and the URLs and states of your open PRs when wai-waycarbon is installed. Its tools reach the running pet over a port on 127.0.0.1, guarded by a random token in a file in its data folder that only you can read.

It talks like an assistant, never in baby talk, and the same temperament from its stats shapes both its lines and its `@` answers. The lines come from fixed pt-BR pools. When the `claude` CLI is installed, it also asks Claude (Haiku 5.5) to write fresh pools in that temperament, using `claude -p --safe-mode` with no tools and no saved session. It sends only the pet's name, species, stats, level, mood and its diary (the last 15 of its 30 notes, with dates); it never sends your sessions, prompts, files or PR URLs. Claude Code itself adds your account details (such as your email) to the model's context, so the persona tells the model never to mention your email, account or personal data. Pools refresh at most every 6 hours, with a 30 minute backoff after a failure: about 4 small calls a day, plus one when a new pet hatches or the pet levels up, each capped at $0.10. A pet you switch to uses its fixed lines until the 6 hours are up, so it gets new lines within a few hours. Pools written before 0.9.0 are dropped and written again. Without `claude`, or when it fails, the pet keeps its fixed lines.

**What it learns while it sleeps.** When it falls asleep, it reads what changed in your open sessions since last time: your messages, the permissions and questions you answered, and the agents' replies cut to 160 characters. From its own chat it reads only your messages. It sends that, with its memories, to Claude (Sonnet 5.5) through `claude -p --safe-mode` with no tools, at most 6 times a day, each capped at $0.10, and keeps the habits Claude finds. Claude is told never to keep secrets, tokens, passwords, email addresses or other personal data, and the pet drops anything that looks like an email address or a token. Memories live in `pet.json` and every pet shares them. Without `claude` it only learns what you teach it.

**What it reads in your Teams.** It reads Teams through your claude.ai Microsoft 365 connector, with `claude -p` on Sonnet 5.5 and only the connector's Teams read tools (`get_me`, `chat_message_search`, `teams_list_chats`, `teams_list_teams`, `teams_list_channels`, `teams_list_channel_messages`); never email, calendar or files, and it never writes, sends or reacts. It reads only your own messages since its last round (at most the last 7 days) and keeps only a short line of what, the person, the due date and the message's link, never the message itself. A round costs about $0.10, capped at $0.50, at most 5 a day. Commitments live in `pet.json`, every pet shares them, and closed ones go 30 days after you close them. With the connector off it says so once a day; without `claude` it never reads Teams.

The pet walks in the dock at the foot of the sidebar, so it only shows while the sidebar is open. **Open card** (or the paw in the activity bar) opens its card in the sidebar: your pending commitments, stats, memories, renaming, the collection and your pets.

Pets from 0.3.x keep working: their old species become the closest line of the new dex (Tatu to Gotinha, Sapo to Larvinha, and so on). Pets of the lines 0.5.0 replaced become their successors: Monstro da ferrugem to Kobold, Verme púrpura to Beholder, Sleipnir to Fada, Tarrasque to Tiamat and Singularidade to Goblin.

State lives in `pet.json` in the extension's data folder (`<config>/extension-data/wai-bichinho/`).
