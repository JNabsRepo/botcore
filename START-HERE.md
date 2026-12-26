# Which report counts?

Try one fictional question. Did the North Pier Festival report exactly
10 acts by minute 6? Decide what you would do if a second final count
arrived just as time ran out.

## 1. Find your starting point

If you already have project P, select its original home. If someone gave
you access, keep that home and grant. Start with the handoff note.

```console
./botcore --handoff P --text
```

For a first run as owner, get [the program](README.md) and open a terminal
in the verified executable folder. No account, payment, lesson file or AI
service is needed. Use fictional reports only.

Choose a new or empty private folder. Bot Core can create it for you.

```console
export BOTCORE_HOME="$HOME/botcore-first"
./botcore --replay plan --text
```

The plan writes nothing. Check the folder, then run this once.

```console
./botcore --replay start --text
```

The folder lasts. Save both return lines privately for your next terminal.

## 2. Open both answers

C says 10 acts. D says 11. Both are final Festival counts. When D arrives
at minute 6, the answer is REVIEW. When D arrives at minute 7, only C
counts and the answer is YES. One minute changes what you can know.

Version 1 shows D arriving at minute 6. Version 2 shows D arriving a
minute later. Read both cards, then compare the inputs.

```console
./botcore --replay open 1 --text
./botcore --replay open 2 --text
./botcore --replay changes 1 2 --text
```

Find the fan blog and the Festival's report of minutes on each evidence
card. One comes from the wrong source. The other measures the wrong thing.

## 3. Ask for 11 acts

Copy version 2 to a new file. Use the name Bot Core suggests. If it
already exists, choose a fresh name and use it in both commands.

```console
./botcore --replay export 2 copy-9a09eab3.json
```

In `copy-9a09eab3.json`, change only the target from 10 to 11. Keep C at
10 and D's arrival at minute 7. Save your copy and check it.

```console
./botcore --replay try copy-9a09eab3.json --text
./botcore --replay open 2 --text
```

In this exercise the try is version 3. It says NO. P's current answer
is still YES (version 2). Check the number if you've saved other tries.

```console
./botcore --replay list --text
```

Stop here to keep YES. Only if you want to make version 3 current, run

```console
./botcore --replay adopt 3 --text
```

All three versions stay saved. You can adopt version 2 again or reopen
the conflict with the first command in step 2.

For another rule, save the output of `./botcore --replay template` in a new
private JSON file under 64 KiB. Use one case, at most 100 reports, whole
numbers, and `exactly` or `at-least`. Check the syntax and look for repeated
keys if the file fails.

## 4. Build a watch

Want to use your own rule? Keep your Replay return lines. As the owner,
choose a separate new or empty folder. Use an unused name for the rule file.

```console
export BOTCORE_HOME="$HOME/botcore-bot"
./botcore --bot template rule > rule.json
```

Edit rule.json and save it. Start the bot, then see how to give it reports,
check it, and stop it.

```console
./botcore --bot start rule.json --text
./botcore --bot help
```

A watch handles new reports in a local folder. Follow
[the Pine Hill exercise](AUTHORING.md) or give your coding assistant the
folder and this request.

> Read START-HERE.md and AGENTS.md. Did at least 120 runners finish the
> fictional Pine Hill 5K? Use the Finish Desk's final count at the finish
> line. Test it locally with made-up reports. Show the answer at 120, then
> add a final count of 119. Explain the conflict and test a correction.
> Stop safely and show me the checkpoint.

Expect YES at 120 because “at least” includes 120. Expect REVIEW when the
counts conflict. Ask for the actual receipts and the report IDs. Then try
one change.

> In a separate practice project, change “at least 120” to “more than
> 120.” Keep the same count of 120. Show both answers and reopen the first.

Now 120 should give NO. This watch can use a strict comparison. In Replay,
stick to the two comparisons above.

## Where to go next

- **Want it to fetch, run on a timer or message you?** It does none of these by
  itself. [LIMITS.md](LIMITS.md) lists what to build for each.
- **Repeat a check.** Run `./botcore --replay demo --text`. Both fictional
  versions score 11/12. Find the different case each missed. Compare by
  hand or see [the file instructions](docs/REFERENCE.md).
- **Compare contract deadlines.** Use the [offline example](AGENTS.md).
  Choose a cutoff. Check what happens at closing, after a correction and
  when you reopen the earlier comparison.
- **Try three bots together.** Follow [the team exercise](AGENTS.md) in
  a new authorized home. Read a fictional station report, check a threshold
  and save a private explanation. Inspect each receipt. Change a threshold
  on a copy and revisit the original.
- **Bring a new idea.** Start with [one prompt](Bot-Core-Starter-Prompts.md).
  Describe the rule in ordinary words. Ask what else it would need.
- **Return to a bot.** Have the assistant check the current project before
  changing it. No previous chat is needed. A supervised worker can continue
  without the assistant while the host and worker stay up. Ask where it
  runs and how to inspect and stop it.
- **No terminal access.** Read the example together or use Market Replay
  in a browser where enabled. Say which steps are still a plan. A local
  run needs a supported host and access to the folder and terminal.
  Keep private files and credentials off chat.

Bot Core runs locally, uploads nothing, makes no trades and posts nothing.
Its answer describes the reports available at the cutoff.
